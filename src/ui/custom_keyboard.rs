//! custom reply keyboards.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::request_share::RequestShareKind;
use super::*;
use crate::ui::dialogs::poll::QuizLock;
use crate::ui::status_note::StatusNote;
use gpui_kit::component::button::*;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use quill::composer::ComposerReplyTo;
use quill::ids::{ChatId, MessageId};
use quill::lang::{keys, tr};
use quill::state::ForceReplyTarget;
use quill::telegram::envelope::{ChatKind, KeyboardButton, KeyboardButtonType, ReplyKeyboard};

/// tdesktop `botKbButton.height`.
const KEYBOARD_BUTTON_HEIGHT: f32 = 38.;
/// The tallest the keyboard gets before it scrolls: tdesktop's
/// `historyComposeFieldMaxHeight` (224px) less a one-line field.
const KEYBOARD_MAX_HEIGHT: f32 = 176.;

impl QuillApp {
    /// B1: the active custom keyboard for the open chat, if any (live or
    /// demo session).
    pub(super) fn open_chat_custom_keyboard(&self) -> Option<(ChatId, MessageId, ReplyKeyboard)> {
        let session = self.session()?;
        let chat_id = session.open_chat_id()?;
        session.custom_keyboard_for_chat(chat_id, &self.message_ui.dismissed_keyboards)
    }

    /// The composer's keyboard button: shows or hides the bot keyboard
    /// (tdesktop `_botKeyboardShow` / `_botKeyboardHide`). `None` when the
    /// open chat has no keyboard.
    pub(super) fn keyboard_toggle_button(&self, cx: &mut Context<Self>) -> Option<Button> {
        let (chat_id, message_id, _) = self.open_chat_custom_keyboard()?;
        let hidden = self
            .message_ui
            .collapsed_keyboards
            .contains(&quill::ids::ChatMessage::new(chat_id, message_id));
        let label = if hidden {
            tr(keys::BOT_KEYBOARD_SHOW)
        } else {
            tr(keys::BOT_KEYBOARD_HIDE)
        };
        Some(
            Button::new("composer-keyboard-toggle")
                .icon(if hidden {
                    gpui_kit::assets::IconName::Keyboard
                } else {
                    gpui_kit::assets::IconName::KeyboardOff
                })
                .ghost()
                .tooltip(label)
                .accessibility_label(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let key = quill::ids::ChatMessage::new(chat_id, message_id);
                    if !this.message_ui.collapsed_keyboards.remove(&key) {
                        this.message_ui.collapsed_keyboards.insert(key);
                    }
                    cx.notify();
                })),
        )
    }

    /// The composer's bot button: the keyboard toggle while the open chat
    /// has a reply keyboard, else tdesktop's `/` button
    /// (`_botCommandStart`), shown in an empty field of a chat whose bots
    /// have commands. Unlike the Menu button, it writes `/` into the field,
    /// which opens the typed command list.
    pub(super) fn composer_bot_button(&self, cx: &mut Context<Self>) -> Option<Button> {
        if let Some(toggle) = self.keyboard_toggle_button(cx) {
            return Some(toggle);
        }
        let session = self.session()?;
        let chat_id = session.open_chat_id()?;
        let has_commands = session
            .command_menu_items(chat_id)
            .iter()
            .any(|item| item.quick_reply.is_none());
        if !has_commands
            || self.chat_ui.is_editing()
            || self.open_chat_force_reply().is_some()
            || !self.pending_attachments().is_empty()
            || !self.composer.read(cx).value().is_empty()
        {
            return None;
        }
        let label = tr(keys::BOT_COMMANDS_START);
        Some(
            Button::new("composer-bot-command-start")
                .icon(gpui_kit::assets::IconName::SquareSlash)
                .ghost()
                .tooltip(label)
                .accessibility_label(label)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_command_menu(cx);
                    this.composer.update(cx, |input, cx| {
                        input.set_value("/", window, cx);
                        input.focus(window, cx);
                        input.set_selected_range(1..1, cx);
                    });
                    this.sync_command_menu(cx);
                })),
        )
    }

    /// B1: the custom keyboard panel rendered above the composer, or
    /// `None` when the open chat has no active `replyMarkupShowKeyboard`.
    /// Sized like tdesktop's `BotKeyboard`: 38px buttons, at most
    /// [`KEYBOARD_MAX_HEIGHT`] tall with the rest scrolling; a keyboard
    /// without `resize_keyboard` fills that height and its rows stretch
    /// (`_maximizeSize`). `is_persistent` has no visual difference (it only
    /// tells TDLib to keep showing the keyboard).
    pub(super) fn custom_keyboard_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (chat_id, message_id, keyboard) = self.open_chat_custom_keyboard()?;
        if self
            .message_ui
            .collapsed_keyboards
            .contains(&quill::ids::ChatMessage::new(chat_id, message_id))
        {
            return None;
        }
        let fill = !keyboard.resize_keyboard;
        let mut grid = div()
            .id(("custom-keyboard-rows", message_id.0 as u64))
            .flex()
            .flex_col()
            .gap_1()
            .px_3()
            .py_2()
            .when(fill, |grid| grid.min_h(px(KEYBOARD_MAX_HEIGHT)));
        for (row_index, row) in keyboard.rows.iter().enumerate() {
            if row.is_empty() {
                continue;
            }
            let mut line = div()
                .id(format!("custom-keyboard-row-{}-{row_index}", message_id.0))
                .flex()
                .gap_1()
                .min_h(px(KEYBOARD_BUTTON_HEIGHT))
                .when(fill, |line| line.flex_1());
            for (button_index, button) in row.iter().enumerate() {
                line = line.child(
                    Self::custom_keyboard_button(
                        chat_id,
                        message_id,
                        row_index,
                        button_index,
                        button,
                        keyboard.one_time,
                        cx,
                    )
                    .flex_1()
                    .min_w_0()
                    .h_auto()
                    .min_h(px(KEYBOARD_BUTTON_HEIGHT)),
                );
            }
            grid = grid.child(line);
        }
        Some(
            div()
                .id(("custom-keyboard", message_id.0 as u64))
                .flex()
                .flex_col()
                .max_h(px(KEYBOARD_MAX_HEIGHT))
                .border_t_1()
                .border_color(border())
                .child(grid)
                .overflow_y_scrollbar()
                .into_any_element(),
        )
    }

    /// B1: tap a `keyboardButtonTypeText` button: the button's text goes
    /// out as a message of its own, whatever the composer holds (tdesktop
    /// `sendBotCommand`). An edit, a forward bar, a tray or the rich
    /// editor in the composer stay as they are; the composer's path would
    /// have made the text the edited message's, the forward's comment or
    /// the files' caption. A one-time keyboard hides once the text went, locally and via
    /// `deleteChatReplyMarkup` (schema 1.8.67, line 13183).
    pub(super) fn press_custom_keyboard_text(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        text: &str,
        one_time: bool,
        cx: &mut Context<Self>,
    ) {
        // Only a button whose text went out takes the keyboard with it: a
        // held-back send (slow mode, an error) leaves it to press again.
        // tdesktop `sendBotCommand`: in a group the text replies to the
        // keyboard's message, so the bot reads it; with one person it takes
        // the reply already set, if any.
        let private = self
            .session()
            .and_then(|session| session.chats.get(&chat_id.0))
            .is_some_and(|chat| {
                matches!(
                    chat.kind,
                    ChatKind::Private { .. } | ChatKind::Secret { .. }
                )
            });
        let reply = if private {
            self.chat_ui.reply().cloned()
        } else {
            Some(ComposerReplyTo::new(chat_id, message_id))
        };
        if self.send_command_text(chat_id, text, reply, cx) {
            // The reply a force-reply set on this message is answered now.
            if self
                .chat_ui
                .reply()
                .is_some_and(|reply| reply.chat_id == chat_id && reply.message_id == message_id)
            {
                self.consume_sent_reply(chat_id, cx);
            }
            if one_time {
                self.dismiss_custom_keyboard(chat_id, message_id, cx);
            }
        }
        cx.notify();
    }

    /// B1: hide a one-time custom keyboard locally and tell TDLib
    /// (`deleteChatReplyMarkup`). Best-effort: the local hide stands even
    /// when offline.
    pub(super) fn dismiss_custom_keyboard(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        cx: &mut Context<Self>,
    ) {
        self.message_ui
            .dismissed_keyboards
            .insert(quill::ids::ChatMessage::new(chat_id, message_id));
        if let Some(live) = self.live.as_mut() {
            let _ = live.driver.delete_chat_reply_markup(chat_id, message_id);
        }
        cx.notify();
    }

    /// B1: apply a drained force-reply target — set the composer's
    /// reply-to and focus the composer (TGX behavior for
    /// `replyMarkupForceReply`). Only when the target chat is open, the
    /// message still exists, and the user has no reply draft already.
    /// Returns whether the reply was armed; a target that was refused is
    /// still waiting for its turn.
    pub(super) fn apply_force_reply(
        &mut self,
        target: ForceReplyTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let ready = self
            .session()
            .filter(|session| session.open_chat_id() == Some(target.chat_id))
            .is_some_and(|session| {
                session
                    .reply_target(target.chat_id, target.message_id)
                    .is_some()
            });
        if !ready || self.chat_ui.has_reply() {
            return false;
        }
        self.begin_reply_to(
            ComposerReplyTo::new(target.chat_id, target.message_id),
            window,
            cx,
        );
        true
    }

    /// B1: set the status-bar note and refresh.
    pub(super) fn set_status_note(&mut self, note: StatusNote, cx: &mut Context<Self>) {
        self.set_note(note);
        cx.notify();
    }

    /// B1: one custom keyboard button. `Text` sends the text; `WebApp` opens
    /// the mini app window (`ui/web_app_ui.rs`); the request buttons open
    /// their share boxes (`ui/request_share.rs`) or the poll box.
    pub(super) fn custom_keyboard_button(
        chat_id: ChatId,
        message_id: MessageId,
        row_index: usize,
        button_index: usize,
        button: &KeyboardButton,
        one_time: bool,
        cx: &mut Context<QuillApp>,
    ) -> Button {
        let element = Button::new(format!(
            "kbd-btn-{}-{row_index}-{button_index}",
            message_id.0
        ))
        .label(button.text.clone())
        .tooltip(Self::custom_keyboard_button_tooltip(&button.kind));
        match &button.kind {
            KeyboardButtonType::Text => {
                let text = button.text.clone();
                element.on_click(cx.listener(move |this, _, _, cx| {
                    this.press_custom_keyboard_text(chat_id, message_id, &text, one_time, cx);
                }))
            }
            KeyboardButtonType::WebApp { url } => {
                let url = url.clone();
                let text = button.text.clone();
                element.on_click(cx.listener(move |this, _, _, cx| {
                    this.open_simple_web_app(chat_id, &text, &url, cx);
                }))
            }
            KeyboardButtonType::RequestPhoneNumber => {
                element.on_click(cx.listener(move |this, _, _, cx| {
                    let bot = this.session().and_then(|s| s.bot_user_id_for_chat(chat_id));
                    match bot {
                        Some(bot_user_id) => this.open_request_share(
                            chat_id,
                            message_id,
                            RequestShareKind::Phone { bot_user_id },
                            cx,
                        ),
                        None => this.set_status_note(
                            StatusNote::info(tr(keys::Q_MISC_ONLY_A_BOT_CAN_ASK)),
                            cx,
                        ),
                    }
                }))
            }
            KeyboardButtonType::RequestLocation => {
                element.on_click(cx.listener(move |this, _, _, cx| {
                    this.press_request_location(chat_id, message_id, one_time, cx);
                }))
            }
            KeyboardButtonType::RequestUsers(spec) => {
                let spec = spec.clone();
                element.on_click(cx.listener(move |this, _, _, cx| {
                    this.open_request_share(
                        chat_id,
                        message_id,
                        RequestShareKind::users(spec.clone()),
                        cx,
                    );
                }))
            }
            KeyboardButtonType::RequestChat(spec) => {
                let spec = spec.clone();
                element.on_click(cx.listener(move |this, _, _, cx| {
                    this.open_request_share(
                        chat_id,
                        message_id,
                        RequestShareKind::chat(spec.clone()),
                        cx,
                    );
                }))
            }
            KeyboardButtonType::RequestManagedBot(spec) => {
                let spec = spec.clone();
                element.on_click(cx.listener(move |this, _, window, cx| {
                    this.press_request_managed_bot(
                        chat_id, message_id, &spec, one_time, window, cx,
                    );
                }))
            }
            KeyboardButtonType::RequestPoll(request) => {
                let lock = QuizLock::from_button(*request);
                element.on_click(cx.listener(move |this, _, window, cx| {
                    // A one-time keyboard hides when the poll is sent: a
                    // cancelled box leaves it.
                    let dismiss = one_time.then_some((chat_id, message_id));
                    this.open_poll_dialog_locked(lock, dismiss, window, cx);
                }))
            }
            _ => element.disabled(true),
        }
    }

    /// B1: short hint for unsupported custom keyboard buttons.
    pub(super) fn custom_keyboard_button_tooltip(kind: &KeyboardButtonType) -> &'static str {
        match kind {
            KeyboardButtonType::Text | KeyboardButtonType::WebApp { .. } => "",
            KeyboardButtonType::RequestPhoneNumber => tr(keys::Q_MISC_SHARE_YOUR_PHONE_NUMBER_WITH),
            KeyboardButtonType::RequestLocation => "",
            KeyboardButtonType::RequestPoll { .. } => "",
            KeyboardButtonType::RequestUsers(_) => tr(keys::Q_MISC_CHOOSE_USERS_TO_SHARE_WITH),
            KeyboardButtonType::RequestChat(_) => tr(keys::Q_MISC_CHOOSE_A_CHAT_TO_SHARE),
            KeyboardButtonType::RequestManagedBot(_) => tr(keys::Q_MISC_CREATE_A_BOT_THIS_BOT),
            KeyboardButtonType::Unknown { .. } => tr(keys::Q_MISC_UNSUPPORTED_BUTTON),
        }
    }
}
