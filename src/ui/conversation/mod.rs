//! conversation header, typing indicators.
#![deny(clippy::indexing_slicing)]

use super::app::{PaneMode, QuillApp, pane_placeholder};
use super::group_panels::SupergroupHeaderExtras;
use super::history::HistoryShared;
use super::history::{album_history_row, history_skeleton, session_history_row};
use super::history_state::ReportedVisible;
use super::style_look::{self, PillKind};
use super::synthetic::BubbleLook;
use super::*;
use crate::ui::chrome::bars::{bar_button, header_height};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::message_scroller::MessageScroller;
use gpui_kit::component::*;
use gpui_kit::gpui::StyleRefinement;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use quill::diagnostics::{DiagnosticSink, MemorySink};
use quill::ids::{ChatId, MessageId};
use quill::lang::{keys, tr};
use quill::local_path::sandboxed_display_path;
use quill::state::{
    ChatSearchJump, ChatSummary, HistoryMessage, InfoPanelTarget, OutboxReceiptView, Session,
};
use quill::subsection_tabs::SubsectionTabsMode;
use quill::telegram::client::copy_and_parse;
use quill::telegram::envelope::{ChatKind, MessageContent, MessageSender};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

/// Rows before the end of a window that stops short of the latest
/// message at which the next newer page is requested.
const NEWER_PREFETCH_ROWS: usize = 8;
/// More rows than this arriving at once (a page, not a message) just appear.
const NEW_ROW_REVEAL_MAX: usize = 3;
pub(super) fn apply_ready_typing(session: &mut Session, sink: &Arc<MemorySink>, seq: &AtomicU64) {
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let json = r#"{"@type":"updateChatAction","chat_id":11,"topic_id":null,"sender_id":{"@type":"messageSenderUser","user_id":11},"action":{"@type":"chatActionTyping"}}"#;
    if let Some(owned) = copy_and_parse(json, seq, &dyn_sink) {
        session.apply(owned);
    }
}

impl QuillApp {
    pub(super) fn conversation_header(
        &self,
        title: &str,
        actions: Option<(ChatId, bool, bool, bool)>,
        typing: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (chat_id, muted, forever, _) = actions.unwrap_or((ChatId(0), false, false, false));
        // Phase 6: the header title opens the info panel for private chats
        // (user profile) and supergroups/channels (group info). Other chat
        // kinds keep the plain title.
        // A channel's direct messages show the channel's profile, as
        // tdesktop draws the monoforum with its broadcast's name and status.
        let admin_header = self.direct_admin_header();
        let info_target = actions.and_then(|(chat_id, _, _, _)| {
            if let Some(target) = admin_header.as_ref().and_then(|h| h.target) {
                return Some(target);
            }
            let chat_id = self.direct_messages_channel().unwrap_or(chat_id);
            self.session().and_then(|s| s.chat_info_target(chat_id))
        });
        // A comment / reply thread titles the header "Discussion" with the
        // reply count as its status line (tdesktop `TopBarWidget` in
        // `Section::Replies`: `lng_manage_discussion_group` plus the custom
        // title); the info panel does not apply.
        let thread_header: Option<(String, String, bool)> =
            actions.and_then(|(chat_id, _, _, _)| {
                let session = self.session()?;
                let thread = session.thread_for_chat(chat_id)?;
                Some((
                    tr(keys::Q_CHAT_DISCUSSION).to_string(),
                    thread.subtitle(),
                    thread.is_comments(),
                ))
            });
        // The info column is the main window's; a chat window's header
        // leaves its toggle out.
        let in_window = self.windows.in_window();
        let info_target = info_target.filter(|_| thread_header.is_none() && !in_window);
        // Parity slice: channel/supergroup header extras — photo,
        // description snippet, primary @username, subscriber/member count,
        // and the linked discussion chat ("Discuss").
        let extras: Option<SupergroupHeaderExtras> = actions.and_then(|(chat_id, _, _, _)| {
            let session = self.session()?;
            let chat = session.chats.get(&chat_id.0)?;
            let (members, online) = session.group_member_counts(chat)?;
            let (is_channel, username) = match chat.kind {
                ChatKind::Supergroup {
                    supergroup_id,
                    is_channel,
                } => (
                    is_channel,
                    session
                        .supergroup_username(supergroup_id)
                        .filter(|name| !name.is_empty())
                        .map(|name| name.to_string()),
                ),
                _ => (false, None),
            };
            Some(SupergroupHeaderExtras {
                is_channel,
                username,
                member_count: (members > 0).then_some(members),
                online_count: online,
            })
        });
        // Your own chat reads "Saved Messages" with a bookmark and no
        // presence line, as in Telegram Desktop.
        let saved = actions.is_some_and(|(chat_id, _, _, _)| {
            self.session().is_some_and(|s| s.is_saved_messages(chat_id))
        });
        // Subsection tabs: an open tab topic titles the header with its
        // name and message count, as Telegram Desktop does.
        let topic_header = actions.and_then(|(chat_id, _, _, _)| {
            self.session()
                .and_then(|s| s.subsection_topic_header(chat_id))
        });
        // Saved Messages: a sublist titles the header with its source chat,
        // a tag filter with the tag.
        let saved_header = self.saved_header();
        let title_text = if let Some((name, _, _)) = &thread_header {
            name.clone()
        } else if let Some((name, _)) = &saved_header {
            name.clone()
        } else if saved {
            tr(keys::SAVED_MESSAGES).to_string()
        } else if let Some((name, _)) = &topic_header {
            name.clone()
        } else if let Some(name) = admin_header.as_ref().and_then(|h| h.title.clone()) {
            name
        } else {
            title.to_string()
        };
        // Phase B4: chat-level auto-delete / self-destruct timer status
        // (`chat.message_auto_delete_time`, schema 1.8.67 lines 3616 /
        // 3627) — shown under the title when a timer is set.
        let ttl_line: Option<String> = actions.and_then(|(chat_id, _, _, _)| {
            self.session()
                .and_then(|s| s.chats.get(&chat_id.0))
                .and_then(|chat| chat.ttl_status_line())
        });
        // Peer activity line: typing wins over other actions, as in
        // tdesktop's `SendActionPainter`.
        let activity_line: Option<quill::state::ActivityLine> =
            actions.and_then(|(chat_id, _, _, _)| {
                self.session()
                    .and_then(|s| s.chats.get(&chat_id.0))
                    .and_then(|chat| chat.peer_activity())
            });
        // Non-typing activity (recording, uploading...) sets no typing
        // senders, so `typing` alone would hide it.
        let typing = typing || activity_line.is_some();
        // One identity block for every chat kind: avatar, title, and a
        // single status line — activity wins, then secret-chat state, then
        // presence or member count, then the muted / timer notes.
        let session = self.session();
        let private_user = match info_target {
            Some(InfoPanelTarget::User(user_id)) if admin_header.is_none() => Some(user_id),
            _ => None,
        };
        let presence = private_user.filter(|_| !saved).and_then(|user_id| {
            let user = session?.user(user_id)?;
            if user.is_bot {
                Some(("bot".to_string(), false))
            } else {
                let line = user.status.display();
                (!line.is_empty()).then(|| (line, user.status.is_online()))
            }
        });
        let meta_line = extras.as_ref().and_then(|ex| {
            let mut meta: Vec<String> = Vec::new();
            if let Some(count) = ex.member_count.filter(|count| *count > 0) {
                let line = quill::inline_members::member_status_line(
                    count,
                    ex.is_channel,
                    ex.online_count,
                );
                meta.push(line);
            }
            if let Some(username) = &ex.username {
                meta.push(format!("@{username}"));
            }
            (!meta.is_empty()).then(|| meta.join(" · "))
        });
        let secret_line = self.secret_status_subtitle(chat_id);
        // A channel's direct messages read "Direct messages" under the
        // channel's name, with its badges and a way back to it.
        let direct_messages = self.direct_messages_channel().is_some();
        // The conversation's animation layer ticks the dots on its own.
        if typing && super::anim_layer::current().is_none() {
            self.request_animation_tick(super::activity_indicator::FPS, cx);
        }
        let status_indicator = if typing {
            Some(
                activity_line
                    .as_ref()
                    .map_or(quill::state::ActivityIndicator::Dots, |l| l.indicator),
            )
        } else {
            None
        };
        let mut tag_status = (!typing).then(|| self.saved_tag_status()).flatten();
        let (status_line, status_accent): (Option<String>, bool) = if typing {
            (
                Some(activity_line.map_or_else(|| tr(keys::Q_CHAT_TYPING).to_string(), |l| l.text)),
                true,
            )
        } else if let Some((_, line, _)) = thread_header.clone() {
            (Some(line), false)
        } else if let Some((line, _)) = &tag_status {
            (Some(line.clone()), false)
        } else if let Some((_, line)) = saved_header.clone() {
            (Some(line), false)
        } else if let Some((_, line)) = topic_header.filter(|(_, line)| !line.is_empty()) {
            (Some(line), false)
        } else if let Some(header) = &admin_header {
            (Some(header.status.clone()), false)
        } else if direct_messages {
            (
                Some(super::direct_messages_chat::direct_messages_line()),
                false,
            )
        } else if let Some((line, accent)) = secret_line {
            (Some(line), accent)
        } else if let Some((line, online)) = presence {
            (Some(line), online)
        } else if let Some(line) = meta_line {
            (Some(line), false)
        } else if muted {
            (
                Some(
                    if forever {
                        tr(keys::Q_CHAT_MUTED_FOREVER)
                    } else {
                        tr(keys::Q_CHAT_MUTED)
                    }
                    .to_string(),
                ),
                false,
            )
        } else {
            (ttl_line.clone(), false)
        };
        // Verified check, Premium status or star, SCAM / FAKE chip after the
        // title. Threads, Saved Messages and topic views title the header
        // with something else, so they carry none.
        let in_direct_topic = admin_header.as_ref().is_some_and(|h| h.title.is_some());
        let badges =
            if thread_header.is_some() || saved || saved_header.is_some() || in_direct_topic {
                Vec::new()
            } else {
                actions
                    .and_then(|(chat_id, _, _, _)| {
                        let session = self.session()?;
                        let chat = self
                            .direct_messages_channel()
                            .and_then(|channel| session.chats.get(&channel.0))
                            .or_else(|| session.chats.get(&chat_id.0))?;
                        Some(session.chat_header_badges(chat))
                    })
                    .unwrap_or_default()
            };
        let chat_id_for_status = actions.map_or(0, |(chat_id, _, _, _)| chat_id.0);
        let verify_icon = if thread_header.is_some() || saved || saved_header.is_some() {
            None
        } else {
            actions.and_then(|(chat_id, _, _, _)| {
                let chat = self.session()?.chats.get(&chat_id.0)?;
                self.bot_verify_icon_path(chat)
            })
        };
        let identity = self.conversation_identity(
            header_view::HeaderIdentity {
                photo: actions
                    .filter(|_| thread_header.is_none() && saved_header.is_none())
                    .and_then(|(chat_id, _, _, _)| {
                        let chat_id = self.direct_messages_channel().unwrap_or(chat_id);
                        self.header_photo(chat_id, &title_text)
                    }),
                title: title_text,
                verify_icon,
                badges,
                status_owner: chat_id_for_status,
                status_line,
                status_tail: tag_status.take().map(|(_, tail)| tail),
                status_accent,
                status_indicator,
                info_target,
                connection: self.header_connection(),
            },
            cx,
        );
        let can_call = private_user.is_some_and(|user_id| {
            session.is_some_and(|s| Self::can_start_secret_chat_with(s, user_id))
        });
        let sizes = self.shape().header_sizes();
        let header = div()
            .id("conversation-header")
            .debug_selector(|| "conversation-header".into())
            .px(px(sizes.side))
            .map(|this| header_height(this, &sizes))
            .map(|this| self.header_frame(this, cx))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                // The title truncates; the action buttons keep their size.
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .gap_1()
                    .min_w_0()
                    .children(
                        self.sidebar_toggle_button(cx)
                            .map(|button| bar_button(button, sizes.button)),
                    )
                    .when(thread_header.is_some(), |this| {
                        this.child(bar_button(self.thread_back_button(cx), sizes.button))
                    })
                    .when(saved_header.is_some(), |this| {
                        this.child(bar_button(self.saved_back_button(cx), sizes.button))
                    })
                    .when(thread_header.is_none() && saved_header.is_none(), |this| {
                        this.children(
                            self.direct_messages_back_button(cx)
                                .map(|button| bar_button(button, sizes.button).into_any_element())
                                .or_else(|| self.newsfeed_return_button(cx))
                                .or_else(|| {
                                    self.chat_back_button(cx).map(|button| {
                                        bar_button(button, sizes.button).into_any_element()
                                    })
                                }),
                        )
                    })
                    .child(identity),
            )
            .when(actions.is_some(), |this| {
                this.child(self.conversation_header_actions(
                    chat_id,
                    thread_header.as_ref(),
                    private_user.filter(|_| can_call),
                    info_target,
                    cx,
                ))
            });
        self.with_selection_bar(chat_id, header, cx)
    }

    /// Whether the open chat shows a composer at all.
    pub(super) fn composer_available(&self, mode: PaneMode) -> bool {
        match mode {
            PaneMode::Synthetic => true,
            PaneMode::Connecting => false,
            PaneMode::Ready => {
                let session = self.session();
                // A frozen account is read-only everywhere.
                if session.is_some_and(|s| s.is_frozen()) {
                    return false;
                }
                let open = session.and_then(|s| s.open_chat_id());
                let chat = open.and_then(|id| session.and_then(|s| s.chats.get(&id.0)));
                // Parity slice 4: posting into a forum topic is supported —
                // `sendMessage` carries `topic_id = messageTopicForum`
                // (schema 1.8.67, lines 12200 / 3004). Closed topics and
                // chats without the basic send permission keep the composer
                // hidden.
                let topic = open.and_then(|id| session.and_then(|s| s.open_topic_info(id)));
                let in_topic = session.is_some_and(|s| s.open_forum_topic().is_some());
                // A group that lets the viewer send nothing swaps the
                // composer for the reason (`composer_restriction`).
                let restricted = self.composer_restriction().is_some();
                match (chat, topic) {
                    (Some(c), Some(t)) => {
                        // The group's default rights bind members, not its
                        // owner and admins (`SendRights::exempt`).
                        let writes = c.can_send_basic_messages()
                            || self
                                .open_send_rights()
                                .is_some_and(|rights| rights.exempt());
                        let closed = session.is_some_and(|s| s.topic_closed_to_viewer(c.id, &t));
                        c.can_post() && !closed && writes && !restricted
                    }
                    // Saved sublists, filtered or not, are read-only views.
                    (Some(_), None) if self.saved_readonly() => false,
                    (Some(c), None) if !in_topic => {
                        c.can_post() && !restricted && self.bottom_action().is_none()
                    }
                    // In a topic whose info hasn't loaded yet: hide the
                    // composer until it arrives (the note says "Loading
                    // topic…").
                    _ => false,
                }
            }
        }
    }
}

/// "Unread messages" above the first unread message (tdesktop
/// `lng_unread_bar_some`, which shows no count): Classic's full-width bar,
/// its label centred in the wide column in the wide layout (tdesktop
/// `UnreadBar::paint`), or a service pill over cards
/// (`chrome::history_parts::unread_mark`). `probe` takes the mark's painted
/// bounds, so the opened history can put it at the top of the view.
pub(in crate::ui) fn unread_divider_shell(
    wide: bool,
    probe: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    metrics: &quill::style::Shape,
    cx: &App,
    customize: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
) -> Stateful<Div> {
    let text = tr(keys::UNREAD_BAR_SOME);
    let theme = cx.theme();
    let ink = super::chrome::history_parts::MarkInk {
        bar: super::chat_palette::service_bg(theme.secondary.opacity(0.7)),
        pill: super::chat_palette::service_bg(theme.secondary),
        text: theme.secondary_foreground,
    };
    let row = customize(
        div()
            .relative()
            .child(
                canvas(|_, _, _| {}, move |bounds, _, _, _| probe.set(Some(bounds)))
                    .absolute()
                    .inset_0()
                    .size_full(),
            )
            .id("unread-divider")
            .debug_selector(|| "unread-bar".to_string())
            .aria_label(text),
    );
    super::chrome::history_parts::unread_mark(
        row,
        text.into(),
        |label| super::chat_wide_ui::wide_column(wide, metrics.message_side_margin, label),
        ink,
        metrics,
    )
}

/// Centered local-day pill between rows ("Today", "12 March"), used outside
/// the main history (e.g. `pinned_messages/view.rs`). Clicking it opens the
/// "Jump to date" calendar, like tdesktop.
pub(in crate::ui) fn day_separator(label: &str, cx: &mut Context<QuillApp>) -> impl IntoElement {
    div().w_full().flex().justify_center().pt_3().pb_1().child(
        date_pill_button(SharedString::from(format!("pinned-day-{label}")), label, cx)
            .role(Role::Heading)
            .aria_label(SharedString::from(label.to_string())),
    )
}

/// A day pill that opens the calendar box (used for the decorative floating
/// date pill and non-history lists).
pub(super) fn date_pill_button(
    id: impl Into<ElementId>,
    label: &str,
    cx: &mut Context<QuillApp>,
) -> Stateful<Div> {
    pill_label(label, cx)
        .id(id)
        .cursor_pointer()
        .on_click(cx.listener(|this, _, _, cx| this.open_jump_date_ui(cx)))
}

/// The day pill itself, shared by the inline separators, the floating date
/// shown while scrolling, and the glass tuner preview. Carries no `.id(...)`
/// or `.role(...)` so callers choose the appropriate semantics.
pub(in crate::ui) fn pill_label(label: &str, cx: &App) -> Div {
    style_look::service_pill(div(), PillKind::Date)
        .bg(style_look::service_fill(super::chat_palette::service_bg(
            cx.theme().secondary,
        )))
        .text_color(cx.theme().secondary_foreground)
        .child(label.to_string())
}

impl QuillApp {
    /// Report the history rows whose bottom edge was on screen at the last
    /// paint as seen (`viewMessages` through the driver), so only messages
    /// the reader could see are marked read. Skipped while the window is inactive —
    /// nothing is "seen" behind another app — and when the set is
    /// unchanged; the driver also drops ids already viewed or in flight.
    pub(super) fn report_visible_history(&mut self, window_active: bool, cx: &mut Context<Self>) {
        self.history.window_active = window_active;
        if !window_active {
            // Nothing is on screen behind another app: a reaction that
            // comes now stays unread until the window is back, which then
            // reports its rows afresh.
            if let Some(reported) = self.history.reported_visible.take()
                && let Some(live) = self.live.as_mut()
            {
                live.driver.session.leave_screen(reported.chat);
            }
            return;
        }
        let Some(chat_id) = self.viewed_chat() else {
            return;
        };
        // Rows painted by another view (a thread just left, the topic
        // before) are not seen in this one: the next paint brings its own.
        let view = self
            .session()
            .map(|session| session.history_view_id(chat_id))
            .unwrap_or_default();
        let ids = match self.history.seen.try_borrow().as_deref() {
            Ok(Some(rows)) if rows.chat == chat_id && rows.view == view && !rows.ids.is_empty() => {
                rows.ids.clone()
            }
            _ => return,
        };
        let open = self
            .session()
            .and_then(|session| session.histories.get(&chat_id.0))
            .map_or(0, |history| history.views.epoch());
        if self.history.reported_visible.as_ref().is_some_and(|last| {
            last.chat == chat_id && last.view == view && last.open == open && last.ids == ids
        }) {
            return;
        }
        // Before `viewMessages`, while the rows still count as unread: an
        // incoming lone emoji plays its interaction effect as it is read.
        let paused = quill::power_saving::on(quill::power_saving::Flag::EmojiChat);
        if let Some(live) = self.live.as_mut() {
            let now_ms = quill::state::unix_ms_now();
            let _ = live
                .driver
                .autoplay_emoji_effects(chat_id, &ids, paused, now_ms);
            // Recorded even when the send fails: the driver keeps the ids
            // queued for the next attempt, and re-reporting every frame
            // would only spin the render loop.
            let queued = matches!(live.driver.view_messages(chat_id, &ids), Ok(Some(_)));
            self.history.reported_visible = Some(ReportedVisible {
                chat: chat_id,
                view,
                open,
                ids,
            });
            if queued {
                self.notify_tick(crate::ui::app_slice::SliceKind::Conversation, cx);
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            session.autoplay_emoji_effects(chat_id, &ids, paused, rand::random());
            self.history.reported_visible = Some(ReportedVisible {
                chat: chat_id,
                view,
                open,
                ids,
            });
        }
    }
}

/// Which part of the conversation column `QuillApp::conversation` builds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ConversationPart {
    /// Call bars, history, bottom tabs and banners: all but the composer.
    /// When the bars float (Floating), the history alone.
    Top,
    /// The header and the bars above the history, floating over it in
    /// their own slice (Floating only).
    Bars,
    /// The composer with its popups, or the note / channel footer that
    /// replaces it.
    Bottom,
}

mod composer_field_view;
mod conversation_part1;
mod header_view;
mod history_message_list;
mod history_reads;
mod history_scroll_memory;
mod history_viewport;
pub(super) use history_viewport::HistoryViewport;
mod album_row_frame;
pub(in crate::ui) mod landing;
mod older_retry;
mod render_history_row_body;
pub(in crate::ui) mod row_build;
pub(in crate::ui) mod row_chrome;
mod row_splice;
mod rows_cache;
pub(super) mod swipe_reply;
mod top_bars;
pub(in crate::ui) mod unread_jump;
mod view_hold;
pub(super) use rows_cache::{HistoryRowsKey, RowsInput};

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "open_position_tests.rs"]
mod open_position_tests;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "bottom_align_tests.rs"]
mod bottom_align_tests;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "thread_root_jump_tests.rs"]
mod thread_root_jump_tests;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "thread_open_tests.rs"]
mod thread_open_tests;

impl QuillApp {
    /// A note in place of a topic's history: Classic's placeholder, or a
    /// service bubble over cards (`chrome::history_parts::pane_note`).
    pub(super) fn pane_note(
        &self,
        title: &'static str,
        body: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let ink = super::chrome::history_parts::MarkInk {
            bar: super::chat_palette::service_bg(theme.secondary.opacity(0.7)),
            pill: super::chat_palette::service_bg(theme.secondary),
            text: theme.secondary_foreground,
        };
        let metrics = self.shape();
        super::chrome::history_parts::pane_note(
            || crate::ui::app::pane_placeholder(title, body, cx).into_any_element(),
            title.into(),
            body.into(),
            &ink,
            &metrics,
        )
    }
}
