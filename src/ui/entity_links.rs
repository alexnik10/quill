//! Clicking, right-clicking and hovering the interactive entities of a
//! message: @mentions, #hashtags, bot commands, links and the rest.
//!
//! Telegram Desktop gives each entity a click handler (`core/click_handler_types.cpp`):
//! a mention resolves the username, a hashtag searches, a command is sent,
//! a hidden link asks first (`quill::link_policy`), phone numbers and
//! cards offer a small menu. A right-click adds the link's copy entry to
//! the message menu, and a text link shows its address as a tooltip.
//!
//! The text element only knows a click happened; [`QuillApp::queue_link`]
//! parks it and [`QuillApp::run_pending_link`] (called from render, which
//! owns the `Window`) acts on it.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::playback_state::ChatMessage;
use super::shell::{DialogKind, QuillShell};
use super::*;
use crate::ui::dismiss_layer::DismissLayer;
use crate::ui::menu_surface::MenuSurface;
use crate::ui::menu_surface::{RowHighlight as _, menu_row_radius};
use crate::ui::status_note::StatusNote;
use gpui_kit::component::button::*;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::composer::{ComposerReplyTo, ComposerSnapshot};
use quill::ids::{ChatId, MessageId};
use quill::lang::{keys, tr, tr_with};
use quill::link_policy::{OpenDecision, open_decision};
use quill::telegram::envelope::{ChatKind, MessageContent, MessageSender};
use quill::text::LinkTarget;
use std::ops::Range;

/// A clicked link waiting for render: the link and the message it is in
/// (chat id, message id).
pub(super) struct PendingLink {
    link: LinkTarget,
    msg_key: (i64, u64),
    /// Queued by a step the UI driver injected: it runs at render as part
    /// of that step (`guard::with_injecting`), so what agents may not do
    /// (open a chat they are not granted, leave Quill) stays refused.
    from_agent: bool,
}

/// The "Open this link?" box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct OpenLinkConfirm {
    pub(super) url: String,
    pub(super) shown: String,
    pub(super) suspicious: Vec<Range<usize>>,
    /// Asked for a poll option's link: tdesktop's "Open Link" box, with the
    /// address, "Open" and "Cancel" only.
    pub(super) from_poll_option: bool,
}

/// The small menu a phone number, card number or date opens on click.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct LinkPopup {
    pub(super) position: Point<Pixels>,
    pub(super) link: LinkTarget,
}

/// The tooltip of the link under the pointer.
pub(super) struct LinkTooltip {
    position: Point<Pixels>,
    text: SharedString,
    stage: TooltipStage,
}

/// Where a link tooltip stands: waiting out the show delay, or shown. The
/// waiting stage owns the timer, so dropping the tooltip (the pointer left,
/// another link, another chat) cancels it and an old timer cannot show a
/// newer tooltip.
enum TooltipStage {
    Waiting { _timer: Task<()> },
    Shown,
}

impl QuillApp {
    /// A link was clicked: act on it at the next render.
    pub(super) fn queue_link(
        &mut self,
        link: LinkTarget,
        msg_key: (i64, u64),
        cx: &mut Context<Self>,
    ) {
        self.chat_ui.link_tooltip = None;
        self.message_ui.pending_link = Some(PendingLink {
            link,
            msg_key,
            from_agent: quill::agent::ui_driver::guard::injecting(),
        });
        cx.notify();
    }

    /// Render-time half of [`Self::queue_link`].
    pub(super) fn run_pending_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(PendingLink {
            link,
            msg_key,
            from_agent,
        }) = self.message_ui.pending_link.take()
        else {
            return;
        };
        self.agent_step(from_agent, |this| this.run_link(link, msg_key, window, cx));
    }

    fn run_link(
        &mut self,
        link: LinkTarget,
        msg_key: (i64, u64),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chat_id = ChatId(msg_key.0);
        let message_id = MessageId(msg_key.1 as i64);
        match link {
            LinkTarget::Url { url, .. }
                if self.live.is_some() && quill::deep_link_types::is_telegram_link(&url) =>
            {
                self.open_link(&url, cx);
            }
            LinkTarget::Url { .. } => match open_decision(&link) {
                OpenDecision::Open => {
                    if let LinkTarget::Url { url, .. } = &link {
                        self.open_link(url, cx);
                    }
                }
                OpenDecision::Confirm {
                    url,
                    shown,
                    suspicious,
                } => {
                    self.message_ui.open_link_confirm = Some(OpenLinkConfirm {
                        url,
                        shown,
                        suspicious,
                        from_poll_option: false,
                    });
                }
            },
            LinkTarget::Mention(name) => {
                let username = name.trim_start_matches('@');
                if self.live.is_some() {
                    self.queue_deep_link(format!("https://t.me/{username}"));
                    self.set_note(StatusNote::silent(tr_with(
                        keys::Q_OPS_OPENING,
                        &[("username", username)],
                    )));
                } else {
                    self.set_note(StatusNote::error(tr(
                        keys::Q_OPS_CANT_OPEN_MENTIONS_WITHOUT_A,
                    )));
                }
            }
            LinkTarget::MentionName { user_id, .. } => {
                self.open_avatar_profile(MessageSender::User { user_id }, window, cx);
            }
            LinkTarget::Hashtag(tag) | LinkTarget::Cashtag(tag) => {
                self.search_for_tag(chat_id, &tag, window, cx);
            }
            LinkTarget::BotCommand(command) => {
                self.send_bot_command(chat_id, message_id, &command, cx);
            }
            LinkTarget::Email(address) => {
                self.open_mail_to(&address, cx);
            }
            LinkTarget::Phone(_) | LinkTarget::BankCard(_) | LinkTarget::DateTime { .. } => {
                if let LinkTarget::BankCard(number) = &link {
                    // Telegram Desktop asks `getBankCardInfo`; the menu
                    // adds the issuer and its links once the answer lands.
                    let number = number.clone();
                    if let Some(live) = self.live.as_mut() {
                        let _ = live.driver.request_bank_card_info(&number);
                    }
                }
                self.chat_ui.link_popup = Some(LinkPopup {
                    position: window.mouse_position(),
                    link,
                });
            }
            LinkTarget::MediaTimestamp { seconds } => {
                self.seek_media_timestamp(chat_id, message_id, seconds, cx);
            }
            LinkTarget::TonAddress(_) => self.open_ton_address_menu(link, window),
        }
        cx.notify();
    }

    /// Copy `text` and say so (Telegram Desktop's "Text copied" toast).
    pub(super) fn copy_entity_text(&mut self, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.set_note(StatusNote::info(tr(keys::Q_OPS_TEXT_COPIED_TO_CLIPBOARD)));
        cx.notify();
    }

    /// Hashtags and cashtags search, as Telegram Desktop: inside a group or
    /// channel, in that chat; from a private chat, everywhere.
    fn search_for_tag(
        &mut self,
        chat_id: ChatId,
        tag: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let in_chat = self
            .session()
            .and_then(|session| session.chats.get(&chat_id.0))
            .is_some_and(|chat| {
                matches!(
                    chat.kind,
                    ChatKind::Supergroup { .. } | ChatKind::BasicGroup { .. }
                )
            })
            && self
                .session()
                .is_some_and(|s| s.open_chat_id() == Some(chat_id));
        if in_chat {
            self.open_chat_search_ui(window, cx);
            let query = tag.to_string();
            self.search_ui
                .chat_input
                .update(cx, |input, cx| input.set_value(&query, window, cx));
            self.sync_chat_search_query(tag, cx);
        } else {
            self.open_global_search_for(tag, window, cx);
        }
    }

    /// A clicked `/command`: send it to the chat, adding `@bot` in a group
    /// when the message came from a bot (`Bot::WrapCommandInChat`).
    fn send_bot_command(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        command: &str,
        cx: &mut Context<Self>,
    ) {
        let session = self.live.as_ref().map(|live| &live.driver.session);
        let session = session.or(self.demo_session.as_deref());
        let Some(session) = session else {
            return;
        };
        if session.open_chat_id() != Some(chat_id) {
            return;
        }
        let in_group = session.chats.get(&chat_id.0).is_some_and(|chat| {
            matches!(
                chat.kind,
                ChatKind::Supergroup { .. } | ChatKind::BasicGroup { .. }
            )
        });
        let bot_username = session
            .loaded_message(chat_id, message_id)
            .and_then(|message| message.sender)
            .and_then(|sender| match sender {
                MessageSender::User { user_id } => session.users.get(&user_id),
                MessageSender::Chat { .. } => None,
            })
            .filter(|user| user.is_bot && !user.username.is_empty())
            .map(|user| user.username.clone());
        let text = match bot_username {
            Some(bot) if in_group && !command.contains('@') => format!("{command}@{bot}"),
            _ => command.to_string(),
        };
        self.send_command_text(chat_id, &text, None, cx);
    }

    /// Send `text` (a `/command`) to `chat_id`, unless slow mode holds it
    /// back; a demo session applies it locally. Whether the text went out
    /// (or was applied in a demo session).
    pub(in crate::ui) fn send_command_text(
        &mut self,
        chat_id: ChatId,
        text: &str,
        reply: Option<ComposerReplyTo>,
        cx: &mut Context<Self>,
    ) -> bool {
        let session = self.live.as_ref().map(|live| &live.driver.session);
        let session = session.or(self.demo_session.as_deref());
        let Some(view_generation) = session.map(|session| session.view_generation) else {
            return false;
        };
        if self.slow_mode_blocked(chat_id, cx) {
            return false;
        }
        if let Some(live) = self.live.as_mut() {
            let snapshot =
                ComposerSnapshot::capture(chat_id, view_generation, text).with_reply(reply);
            let sent = live.driver.send_snapshot(&snapshot).is_ok();
            self.screen.connection.set_note_for(
                &self.screen.windows,
                if sent {
                    StatusNote::silent(tr(keys::Q_OPS_SENDING))
                } else {
                    StatusNote::error(tr(keys::Q_OPS_COULD_NOT_SEND_THE_COMMAND))
                },
            );
            sent
        } else {
            self.apply_demo_outgoing(text, None, None);
            self.set_note(StatusNote::silent(tr(
                keys::Q_OPS_DEMO_SEND_APPLIED_LOCALLY_NO,
            )));
            true
        }
    }

    /// A media-timestamp link: seek the message's own voice, audio or
    /// video, or the one it replies to; a YouTube preview opens at the
    /// moment (Telegram Desktop `OpenMediaTimestamp`).
    pub(super) fn seek_media_timestamp(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        seconds: i32,
        cx: &mut Context<Self>,
    ) {
        use quill::media_timestamp::{SeekTarget, clamp_seek, seek_target};
        let Some(session) = self.session() else {
            return;
        };
        let message = |id: i64| session.loaded_message(chat_id, MessageId(id));
        let own = message(message_id.0);
        let replied = own
            .and_then(|message| message.reply_to.as_ref())
            .filter(|reply| reply.is_same_chat(chat_id))
            .and_then(|reply| message(reply.message_id().0));
        let target = [own, replied]
            .into_iter()
            .flatten()
            .find_map(|message| Some((message, seek_target(&message.content, seconds)?)));
        let Some((target, kind)) = target else {
            self.set_note(StatusNote::silent(tr(keys::Q_OPS_NOTHING_TO_SEEK)));
            return;
        };
        let target_id = target.id;
        match (&target.content, kind) {
            (MessageContent::VoiceNote(voice), SeekTarget::VoiceNote) => {
                let (file_id, listened, duration) =
                    (voice.file_id, voice.is_listened, voice.duration);
                let secs = clamp_seek(seconds, duration);
                self.playback
                    .positions
                    .insert(ChatMessage::new(chat_id, target_id), secs);
                if self.playback.active.voice() == Some(target_id)
                    && self.playback.active.chat().is_none_or(|c| c == chat_id)
                {
                    self.seek_active_to(secs, cx);
                } else {
                    self.toggle_voice_playback(
                        chat_id,
                        target_id,
                        file_id,
                        listened,
                        f64::from(duration),
                        cx,
                    );
                }
            }
            (MessageContent::Audio(audio), SeekTarget::Audio) => {
                let (file_id, duration) = (audio.file_id, audio.duration);
                let secs = clamp_seek(seconds, duration);
                self.playback
                    .positions
                    .insert(ChatMessage::new(chat_id, target_id), secs);
                if self.playback.active.audio() == Some(target_id)
                    && self.playback.active.chat().is_none_or(|c| c == chat_id)
                {
                    self.seek_active_to(secs, cx);
                } else {
                    self.toggle_audio_playback(
                        chat_id,
                        target_id,
                        file_id,
                        f64::from(duration),
                        cx,
                    );
                }
            }
            (MessageContent::Video(video), SeekTarget::Video) => {
                let key = ChatMessage::new(chat_id, target_id);
                self.viewer.pending_seek = Some((key, clamp_seek(seconds, video.duration)));
                self.open_media_viewer(chat_id, target_id, cx);
            }
            (_, SeekTarget::Web(url)) => self.open_link(&url, cx),
            _ => {}
        }
    }

    /// Remember a right-press on a link; the message menu picks it up if
    /// it opens at this very point.
    ///
    /// The note lives for this press only: the menu opens in the same
    /// event, and whatever is left when it ends is dropped (the press holds
    /// the task that ends it), so a press where no menu opened cannot hand
    /// its link to a later menu at the same point.
    pub(super) fn note_right_clicked_link(
        &mut self,
        position: Point<Pixels>,
        link: LinkTarget,
        cx: &mut Context<Self>,
    ) {
        self.chat_ui.link_tooltip = None;
        self.note_right_press(position, Some(link), None, cx);
    }

    /// Note what a right-press is over. Notes of one press (a link inside a
    /// task) share the slot; a press elsewhere replaces it.
    pub(super) fn note_right_press(
        &mut self,
        position: Point<Pixels>,
        link: Option<LinkTarget>,
        item: Option<quill::composer::ReplyItem>,
        cx: &mut Context<Self>,
    ) {
        let (mut link, mut item) = (link, item);
        if let super::message_state::RightPress::Pressed {
            position: at,
            link: earlier_link,
            item: earlier_item,
            ..
        } = std::mem::take(&mut self.message_ui.right_press)
            && at == position
        {
            link = link.or(earlier_link);
            item = item.or(earlier_item);
        }
        let end = self.spawn_scoped(cx, async move |this, cx| {
            let _ = this.update(cx, |this, _| {
                this.message_ui.right_press = Default::default();
            });
        });
        self.message_ui.right_press = super::message_state::RightPress::Pressed {
            position,
            link,
            item,
            _end: end,
        };
    }

    /// What the right-press that opened a menu at `position` was over. The
    /// press is spent either way.
    pub(super) fn take_right_press(
        &mut self,
        position: Point<Pixels>,
    ) -> (Option<LinkTarget>, Option<quill::composer::ReplyItem>) {
        match std::mem::take(&mut self.message_ui.right_press) {
            super::message_state::RightPress::Pressed {
                position: at,
                link,
                item,
                ..
            } if at == position => (link, item),
            _ => (None, None),
        }
    }

    /// The link of the right-press that opened a menu, wherever it was
    /// pressed (a menu built by a view that has no position of its own).
    pub(super) fn take_right_press_link(&mut self) -> Option<LinkTarget> {
        match std::mem::take(&mut self.message_ui.right_press) {
            super::message_state::RightPress::Pressed { link, .. } => link,
            super::message_state::RightPress::None => None,
        }
    }

    /// The pointer entered a link that has a tooltip (or left one).
    pub(super) fn set_link_tooltip(
        &mut self,
        hover: Option<(Point<Pixels>, String)>,
        cx: &mut Context<Self>,
    ) {
        match hover {
            Some((position, text)) => {
                // Same delay as every kit tooltip (`ui::tooltip_timing`).
                let delay = super::tooltip_timing::show_delay(cx);
                let timer = self.spawn_scoped(cx, async move |this, cx| {
                    cx.background_executor().timer(delay).await;
                    let _ = this.update(cx, |this, cx| {
                        if let Some(tooltip) = this.chat_ui.link_tooltip.as_mut() {
                            tooltip.stage = TooltipStage::Shown;
                            cx.notify();
                        }
                    });
                });
                self.chat_ui.link_tooltip = Some(LinkTooltip {
                    position,
                    text: text.into(),
                    stage: TooltipStage::Waiting { _timer: timer },
                });
            }
            None => {
                if self
                    .chat_ui
                    .link_tooltip
                    .take()
                    .is_some_and(|t| matches!(t.stage, TooltipStage::Shown))
                {
                    cx.notify();
                }
            }
        }
    }

    /// The link tooltip, once the pointer has rested on the link.
    pub(super) fn link_tooltip_overlay(&self, cx: &App) -> Option<AnyElement> {
        let tooltip = self
            .chat_ui
            .link_tooltip
            .as_ref()
            .filter(|t| matches!(t.stage, TooltipStage::Shown))?;
        Some(
            div()
                .id("link-tooltip")
                .absolute()
                .left(tooltip.position.x + px(12.))
                .top(tooltip.position.y + px(18.))
                .max_w(px(420.))
                .px_2()
                .py_1()
                .menu_surface(self.look(), cx)
                .text_xs()
                .text_color(text_menu())
                .child(tooltip.text.clone())
                .into_any_element(),
        )
    }

    /// The menu of a phone number, card number, date or TON address.
    pub(super) fn link_popup_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.chat_ui.link_popup.as_ref()?;
        self.link_popup_overlay_body(cx)
    }

    /// `link_popup_overlay` past its cheap check. A debug build reserves this
    /// builder's whole frame on entry, so frames that show nothing skip
    /// it (docs/decisions/main-thread-stack.md).
    /// The outer function repeats this body's first check; keep the two in step.
    #[inline(never)]
    fn link_popup_overlay_body(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let popup = self.chat_ui.link_popup.clone()?;
        let (label, text) = match &popup.link {
            LinkTarget::Phone(number) => (tr(keys::Q_OPS_COPY_PHONE_NUMBER), number.clone()),
            LinkTarget::BankCard(number) => (tr(keys::Q_OPS_COPY_CARD_NUMBER), number.clone()),
            LinkTarget::TonAddress(address) => (tr(keys::Q_OPS_COPY_ADDRESS), address.clone()),
            LinkTarget::DateTime { unix_time, label } => (
                tr(keys::Q_OPS_COPY_DATE),
                if label.trim().is_empty() {
                    super::message_text::format_unix_date_time(i64::from(*unix_time))
                } else {
                    label.clone()
                },
            ),
            _ => return None,
        };
        let row_hover = cx.theme().accent;
        // Issuer title and the open-URL actions of a looked-up card.
        let (card_title, card_actions) = match (&popup.link, self.session()) {
            (LinkTarget::BankCard(number), Some(session)) => session
                .payments
                .bank_card
                .as_ref()
                .filter(|lookup| &lookup.number == number)
                .and_then(|lookup| lookup.info())
                .map(|info| (info.title.clone(), info.actions.clone()))
                .unwrap_or_default(),
            _ => Default::default(),
        };
        // A TON address also opens on the blockchain explorer (iOS "View
        // in Explorer") and offers "Send Money", which opens the shared
        // notice: Quill can't send.
        let ton_address = match &popup.link {
            LinkTarget::TonAddress(address) => Some(address.clone()),
            _ => None,
        };
        let explorer_row = ton_address.clone().map(|address| {
            super::ton_wallet_ui::explorer_menu_row(
                "link-popup-explorer",
                address,
                |this| this.chat_ui.link_popup = None,
                None,
                cx,
            )
        });
        let wallet_on = self.session().is_some_and(|s| s.ton_wallet.can_use);
        let send_row = (ton_address.is_some() && wallet_on).then(|| {
            super::ton_wallet_ui::send_money_menu_row(
                "link-popup-send-money",
                |this| this.chat_ui.link_popup = None,
                None,
                cx,
            )
        });
        Some(
            DismissLayer::menu(
                "link-popup-overlay",
                cx.listener(|this, _, _, cx| {
                    this.chat_ui.link_popup = None;
                    cx.notify();
                }),
            )
            .anchored(
                popup.position,
                div()
                    .id("link-popup-panel")
                    .occlude()
                    .min_w(px(180.))
                    .px_1()
                    .py_1()
                    .menu_surface(self.look(), cx)
                    .when(!card_title.is_empty(), |panel| {
                        panel.child(
                            div()
                                .id("link-popup-card-title")
                                .px_3()
                                .py_1p5()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(text_menu())
                                .child(card_title.clone()),
                        )
                    })
                    .child(
                        div()
                            .id("link-popup-copy")
                            .flex()
                            .items_center()
                            .gap_3()
                            .px_3()
                            .py_1p5()
                            .rounded(menu_row_radius(self.look(), cx))
                            .cursor_pointer()
                            .text_sm()
                            .text_color(text_menu())
                            .hover_highlight(row_hover, cx)
                            .role(gpui_kit::Role::MenuItem)
                            .aria_label(label)
                            .child(Icon::new(gpui_kit::assets::IconName::Copy).size(px(16.)))
                            .child(label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.chat_ui.link_popup = None;
                                if ton_address.is_some() {
                                    this.copy_ton_address(text.clone(), cx);
                                } else {
                                    this.copy_entity_text(text.clone(), cx);
                                }
                            })),
                    )
                    .when_some(explorer_row, |panel, row| panel.child(row))
                    .when_some(send_row, |panel, row| panel.child(row))
                    .children(card_actions.into_iter().enumerate().map(|(index, action)| {
                        let url = action.url;
                        let label: SharedString = action.text.into();
                        div()
                            .id(("link-popup-card-action", index))
                            .flex()
                            .items_center()
                            .gap_3()
                            .px_3()
                            .py_1p5()
                            .rounded(menu_row_radius(self.look(), cx))
                            .cursor_pointer()
                            .text_sm()
                            .text_color(text_menu())
                            .hover_highlight(row_hover, cx)
                            .role(gpui_kit::Role::MenuItem)
                            .aria_label(label.clone())
                            .child(label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.chat_ui.link_popup = None;
                                this.open_link(&url, cx);
                            }))
                    })),
                self.look(),
                cx,
            )
            .into_any_element(),
        )
    }

    /// kit `Dialog` for the "Open this link?" box (`DialogKind::OpenLink`).
    pub(super) fn build_open_link_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::OpenLink, |this, _, cx| {
                this.message_ui.open_link_confirm = None;
                cx.notify();
            });
        app.update(cx, |this, cx| {
            let confirm = this
                .message_ui
                .open_link_confirm
                .clone()
                .unwrap_or(OpenLinkConfirm {
                    url: String::new(),
                    shown: String::new(),
                    suspicious: Vec::new(),
                    from_poll_option: false,
                });
            let marked = !confirm.suspicious.is_empty();
            let mut highlights: Vec<(Range<usize>, HighlightStyle)> = confirm
                .suspicious
                .iter()
                .map(|range| {
                    (
                        range.clone(),
                        HighlightStyle {
                            font_weight: Some(FontWeight::BOLD),
                            color: Some(danger_bright().into()),
                            ..Default::default()
                        },
                    )
                })
                .collect();
            if !marked
                && let Some(host) = quill::link_policy::host_of(&confirm.shown)
                && let Some(at) = confirm.shown.to_lowercase().find(&host)
            {
                // Telegram Desktop bolds the domain of an ordinary address.
                highlights.push((
                    at..at + host.len(),
                    HighlightStyle {
                        font_weight: Some(FontWeight::BOLD),
                        ..Default::default()
                    },
                ));
            }
            let url = confirm.url.clone();
            let shown = confirm.shown.clone();
            let from_poll_option = confirm.from_poll_option;
            let body = div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .text_color(text_muted())
                        .child(StyledText::new(confirm.shown.clone()).with_highlights(highlights)),
                )
                .when(marked, |this| {
                    this.child(
                        div()
                            .text_sm()
                            .text_color(text_muted())
                            .child(tr(keys::OPEN_LINK_SUSPICIOUS_CHARS)),
                    )
                })
                .into_any_element();
            let footer = div()
                .flex()
                .justify_end()
                .gap_2()
                .when(!from_poll_option, |this| {
                    this.child(
                        Button::new("open-link-copy")
                            .label(tr(keys::CONTEXT_COPY_LINK))
                            .ghost()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.copy_entity_text(shown.clone(), cx);
                            })),
                    )
                })
                .child(
                    Button::new("open-link-cancel")
                        .label(tr(keys::CANCEL))
                        .ghost()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.message_ui.open_link_confirm = None;
                            cx.notify();
                            this.close_kit_dialog_if_done(DialogKind::OpenLink, window, cx);
                        })),
                )
                .child(
                    Button::new("open-link-open")
                        .label(tr(keys::Q_OPS_OPEN))
                        .primary()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.message_ui.open_link_confirm = None;
                            this.open_link(&url, cx);
                            this.close_kit_dialog_if_done(DialogKind::OpenLink, window, cx);
                        })),
                );
            dialog
                .overlay(true)
                .title(crate::ui::shell::dialog_title(if from_poll_option {
                    tr(keys::Q_OPS_OPEN_LINK)
                } else {
                    tr(keys::Q_OPS_OPEN_THIS_LINK)
                }))
                .content(crate::ui::shell::one_shot_dialog_content(body))
                .footer(footer)
                .on_close(on_close)
        })
    }
}

crate::ui::shell::register_dialogs! {
    /// "Open this link?" for a hidden or look-alike message link.
    OpenLink => DialogSpec::new(
        3300,
        |app| app.message_ui.open_link_confirm.is_some(),
        QuillApp::build_open_link_dialog,
    )
    .per_window()
    .close(|app, _, cx| {
            app.message_ui.open_link_confirm = None;
            cx.notify();
        }),
}
