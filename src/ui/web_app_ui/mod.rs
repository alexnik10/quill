//! Mini apps, the window side (docs/decisions/codex-miniapp-webview.md).
//!
//! Every mini app runs in `quill-webview`, a helper process next to the
//! Quill executable that owns the system web view. This module starts it,
//! feeds it commands over its stdin and reads its events from its stdout
//! (`quill-webview-protocol`), and is the only place that decides what a
//! bridge event may do: links go through the link policy, consent prompts
//! are shown and answered here, TDLib is called from here.
//!
//! Telegram Desktop's behaviour is the model (`bot_attach_web_view.cpp`,
//! `attach_bot_webview.cpp`): the first open of a bot's app asks once
//! ("By launching this mini app, you agree to..."), adding an attachment
//! menu bot asks with an optional "allow messages" checkbox, and the
//! bridge's write-access and clipboard requests ask in a popup over the
//! app. Payments (`web_app_open_invoice`) are out of scope and refused.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::attach_bots::AttachMenuEntry;
use super::shell::{DialogKind, QuillShell};
use crate::ui::status_note::StatusNote;
use awaited::Awaited;
use gpui_kit::component::button::*;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::*;
use gpui_kit::*;
use popups::{PopupId, PopupOwner, PopupPurpose, Shown};
use quill::deep_link_types::is_telegram_link;
use quill::ids::ChatId;
use quill::lang::{keys, tr, tr_with};
use quill::link_policy::{OpenDecision, open_decision};
use quill::state::{DeepLinkAction, WebAppOpenResult, WriteAccessResult, WriteAnswer};
use quill::telegram::envelope::{AttachChatKind, AttachmentMenuBot, ChatKind, MessageSender};
use quill::text::LinkTarget;
use quill::web_app::bridge::{
    BridgeReply, ColorSpec, WebAppEvent, parse_event, refused_request_reply,
};
use quill::web_app::theme::{Rgb, ThemeParams};
use quill::web_app::{LaunchSource, MINI_APP_TERMS_URL, WebAppLaunch, menu_items, trust};
use quill_webview_protocol::{
    BottomButton, HelperEvent, HostCommand, MenuItem, Popup, PopupButton, ShellEvent, decode,
    encode,
};
use std::cell::Cell;
use std::collections::HashMap;
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

/// What a launch needs before TDLib is asked, kept while a box is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::ui) enum PendingOpen {
    /// `openWebApp` in `chat_id` (menu button, inline button).
    Open {
        chat_id: ChatId,
        bot_id: i64,
        url: String,
        source: LaunchSource,
    },
    /// `getWebAppUrl` (keyboard button).
    Simple {
        chat_id: ChatId,
        bot_id: i64,
        url: String,
        button_text: String,
    },
    /// `getMainWebApp`.
    Main {
        chat_id: Option<ChatId>,
        bot_id: i64,
        start_parameter: String,
    },
    /// `getWebAppLinkUrl` (`t.me/bot/app`).
    Link {
        chat_id: Option<ChatId>,
        bot_id: i64,
        short_name: String,
        start_parameter: String,
    },
    /// `openWebApp` with an empty URL (attachment menu).
    Attach {
        chat_id: ChatId,
        bot_id: i64,
        /// The topic or thread the menu was pressed in, and its reply bar.
        place: quill::connect::SendPlace,
        reply: Option<quill::telegram::requests::SendReply>,
    },
}

impl PendingOpen {
    fn bot_id(&self) -> i64 {
        match self {
            Self::Open { bot_id, .. }
            | Self::Simple { bot_id, .. }
            | Self::Main { bot_id, .. }
            | Self::Link { bot_id, .. }
            | Self::Attach { bot_id, .. } => *bot_id,
        }
    }
}

/// The box in the main window (`DialogKind::WebAppConfirm`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum WebAppConfirm {
    /// First open of a bot's app (tdesktop `confirmOpen`).
    OpenTerms {
        then: PendingOpen,
        /// The bot asks to message the person (named app links).
        request_write: bool,
        allow_write: bool,
    },
    /// The bot asks to be added to the attachment menu (tdesktop
    /// `requestAddToMenu`).
    AddToMenu {
        bot: AttachmentMenuBot,
        allow_write: bool,
        then: PendingOpen,
    },
    /// "Remove from menu" in the app's menu (tdesktop
    /// `lng_bot_remove_from_menu_sure`).
    RemoveFromMenu { bot_id: i64, name: String },
}

/// Something only a render (with the `Window`) can do.
#[derive(Debug, Clone, PartialEq, Eq)]
enum RenderAction {
    /// `web_app_switch_inline_query` into the composer of the chat the app
    /// was opened from (tdesktop `switchInlineQuery(thread, ..)`), wherever
    /// it shows; the main window's open chat when the launch has none.
    SwitchInline { query: String, chat: Option<ChatId> },
    /// The menu's "Open bot".
    OpenBotChat { bot_id: i64 },
    /// `web_app_open_invoice`: the checkout for the slug.
    OpenInvoice { slug: String },
}

/// The helper process and the app it shows.
pub(super) struct MiniAppWindow {
    child: Option<Child>,
    writer: helper_pipe::HelperWriter,
    helper: launch_flow::HelperState,
    events: mpsc::Receiver<HelperEvent>,
    launch: WebAppLaunch,
    theme: ThemeParams,
    /// The app asked to confirm before it closes (`setup_closing_behavior`).
    closing_confirmation: bool,
    settings_button: bool,
    /// The popups no stage waits on, by what they were for. A stage's own
    /// popup is not here: the stage holds the id.
    popups: HashMap<PopupId, PopupPurpose>,
    popup_seq: u64,
    /// The window (`None`: the main window) whose flow opened the app: the
    /// poll's steps and the helper's events open their boxes and notes there.
    launch_window: Option<ChatId>,
    write_access: launch_flow::WriteAccess,
    privacy_policy_url: Option<String>,
    in_attachment_menu: bool,
    emoji: emoji_status::EmojiStatusFlow,
    phone: phone::PhoneFlow,
    invoice: Option<invoice::InvoiceWatch>,
}

/// Everything mini-app related on [`QuillApp`].
/// The open app's `closeWebApp` goes to its own client, and its helper
/// window closes. The open calls still waiting in the session (which goes
/// to the background with the client) are dropped there, and an answer
/// not yet shown is closed; the boxes' waits and the 30 ms poll go with
/// the value.
impl crate::ui::on_screen::Farewell for MiniApps {
    fn farewell(
        app: &mut QuillApp,
        _: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<QuillApp>,
    ) {
        app.close_mini_app_window(cx);
        if let Some(live) = app.live.as_mut() {
            live.driver.forget_web_app_launches();
        }
    }
}

#[derive(Default)]
pub(super) struct MiniApps {
    pub(super) window: Option<MiniAppWindow>,
    /// The launch's answer or box it waits on.
    flow: launch_flow::LaunchFlow,
    /// What only a render can do, in the order it was asked: two asked
    /// before the next render both run.
    render_actions: Vec<RenderAction>,
    /// Bots whose "Emoji Status" switch the person turned off on the open
    /// profile, so it stays to turn on again (`bot_permissions`); cleared
    /// when the profile panel changes or closes.
    pub(super) emoji_access_shown: std::collections::HashSet<quill::ids::OfAccount<i64>>,
    /// The `sendWebAppData` requests this account's apps sent and whose
    /// outcome is still to be reported: an outcome of any other request is
    /// not reported here.
    data_sends: Vec<quill::ids::RequestId>,
    /// The poll task, alive while a window is.
    poll: Option<Task<()>>,
}

impl QuillApp {
    /// The window the mini-app flow runs for (`None`: the main window).
    #[cfg(test)]
    pub(in crate::ui) fn mini_app_window(&self) -> Option<quill::ids::ChatId> {
        self.mini_apps
            .window
            .as_ref()
            .and_then(|window| window.launch_window)
    }

    /// The chat window `chat` closed: a mini-app flow started there goes
    /// on as the main window's (its boxes and toasts show there).
    pub(in crate::ui) fn mini_app_window_closed(&mut self, chat: quill::ids::ChatId) {
        if let Some(window) = self.mini_apps.window.as_mut()
            && window.launch_window == Some(chat)
        {
            window.launch_window = None;
        }
    }

    /// The account a mini app opens for: its web view storage and its
    /// first-open consent are this account's.
    pub(super) fn web_app_account(&self) -> String {
        self.session()
            .map(|session| session.account.to_string())
            .unwrap_or_else(|| "default".into())
    }
}

/// Where the helper executable is: next to Quill's own (the app bundle's
/// `Contents/MacOS`, the Linux and Windows package directories, and
/// `target/<profile>` for developer runs).
pub(super) fn helper_path() -> Option<std::path::PathBuf> {
    quill::proxy_carrier::helper::helper_program()
}

/// The web view's storage for one bot of one account: cookies and local
/// storage never cross bots (tdesktop keeps a `webview` folder per bot).
/// WebView2 and WebKitGTK take a directory; WKWebView takes a 128-bit
/// data-store identifier ([`data_store_id`]), so both are passed.
fn data_dir(account: &str, bot_id: i64) -> Option<std::path::PathBuf> {
    let root = quill::settings::safe_app_root()?;
    Some(quill::account_data::webview_dir(&root, account).join(format!("bot-{bot_id}")))
}

/// The WebKit data store of one bot of one account, salted per signed-in
/// user ([`quill::account_data::webview_store_id`]).
fn data_store_id(account: &str, bot_id: i64) -> String {
    let root = quill::settings::safe_app_root();
    quill::account_data::webview_store_id(root.as_deref(), account, bot_id)
}

fn hsla_rgb(color: Hsla) -> Rgb {
    let rgba = Rgba::from(color);
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    Rgb(channel(rgba.r), channel(rgba.g), channel(rgba.b))
}

/// The kit theme as the mini app sees it.
pub(super) fn theme_params(cx: &App) -> ThemeParams {
    let theme = cx.theme();
    ThemeParams {
        background: hsla_rgb(theme.background),
        secondary_background: hsla_rgb(theme.sidebar),
        header_background: hsla_rgb(theme.background),
        bottom_bar_background: hsla_rgb(theme.background),
        section_background: hsla_rgb(theme.background),
        section_separator: hsla_rgb(theme.border),
        text: hsla_rgb(theme.foreground),
        accent_text: hsla_rgb(theme.primary),
        section_header_text: hsla_rgb(theme.muted_foreground),
        subtitle_text: hsla_rgb(theme.muted_foreground),
        destructive_text: hsla_rgb(theme.danger),
        hint: hsla_rgb(theme.muted_foreground),
        link: hsla_rgb(theme.link),
        button: hsla_rgb(theme.primary),
        button_text: hsla_rgb(theme.primary_foreground),
        dark: theme.is_dark(),
    }
}

fn popup(title: &str, message: String, buttons: Vec<(&str, &str, &str)>) -> Popup {
    Popup {
        id: String::new(),
        title: title.to_string(),
        message,
        buttons: buttons
            .into_iter()
            .map(|(id, text, kind)| PopupButton {
                id: id.to_string(),
                text: text.to_string(),
                kind: kind.to_string(),
            })
            .collect(),
    }
}

impl QuillApp {
    // Launch points ----------------------------------------------------------

    /// The bot's menu button (`botMenuButton.url`).
    pub(super) fn open_bot_menu_web_app(&mut self, url: &str, cx: &mut Context<Self>) {
        let Some((chat_id, bot_id)) = self.session().and_then(|session| {
            let chat_id = session.open_chat_id()?;
            Some((chat_id, session.bot_user_id_for_chat(chat_id)?))
        }) else {
            self.set_status_note(
                StatusNote::silent(tr(keys::Q_MEDIA_OPEN_THE_BOTS_CHAT_TO)),
                cx,
            );
            return;
        };
        self.start_web_app(
            PendingOpen::Open {
                chat_id,
                bot_id,
                url: url.to_string(),
                source: LaunchSource::MenuButton,
            },
            cx,
        );
    }

    /// An inline keyboard `web_app` button: the app belongs to the
    /// message's sender bot.
    pub(super) fn open_inline_web_app(
        &mut self,
        chat_id: ChatId,
        message_id: quill::ids::MessageId,
        url: &str,
        cx: &mut Context<Self>,
    ) {
        let bot_id = self.session().and_then(|session| {
            let message = session.loaded_message(chat_id, message_id)?;
            match message.sender {
                Some(MessageSender::User { user_id })
                    if session.users.get(&user_id).is_some_and(|user| user.is_bot) =>
                {
                    Some(user_id)
                }
                _ => session.bot_user_id_for_chat(chat_id),
            }
        });
        let Some(bot_id) = bot_id else {
            self.set_status_note(StatusNote::info(tr(keys::Q_MEDIA_ONLY_A_BOT_CAN_OPEN)), cx);
            return;
        };
        self.start_web_app(
            PendingOpen::Open {
                chat_id,
                bot_id,
                url: url.to_string(),
                source: LaunchSource::InlineButton,
            },
            cx,
        );
    }

    /// A custom keyboard `web_app` button ("simple" app).
    pub(super) fn open_simple_web_app(
        &mut self,
        chat_id: ChatId,
        button_text: &str,
        url: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(bot_id) = self
            .session()
            .and_then(|session| session.bot_user_id_for_chat(chat_id))
        else {
            self.set_status_note(StatusNote::info(tr(keys::Q_MEDIA_ONLY_A_BOT_CAN_OPEN)), cx);
            return;
        };
        self.start_web_app(
            PendingOpen::Simple {
                chat_id,
                bot_id,
                url: url.to_string(),
                button_text: button_text.to_string(),
            },
            cx,
        );
    }

    /// The profile's "Open App", the Apps tab, `t.me/bot?startapp`.
    pub(super) fn open_main_web_app(
        &mut self,
        bot_id: i64,
        start_parameter: &str,
        cx: &mut Context<Self>,
    ) {
        let chat_id = self.private_chat_with(bot_id);
        self.start_web_app(
            PendingOpen::Main {
                chat_id,
                bot_id,
                start_parameter: start_parameter.to_string(),
            },
            cx,
        );
    }

    /// The launch of the attach menu's `bot_id`, with the topic or thread
    /// and the reply as they are when it is pressed.
    pub(in crate::ui) fn attach_launch(
        &mut self,
        chat_id: ChatId,
        bot_id: i64,
        cx: &mut Context<Self>,
    ) -> PendingOpen {
        PendingOpen::Attach {
            chat_id,
            bot_id,
            reply: self.send_reply_for(chat_id, cx),
            place: self.send_place_of(chat_id),
        }
    }

    /// Where a send to `chat_id` goes now.
    fn send_place_of(&self, chat_id: ChatId) -> quill::connect::SendPlace {
        self.live
            .as_ref()
            .map(|live| live.driver.send_place(chat_id))
            .unwrap_or_default()
    }

    /// An attachment menu bot from the paperclip menu, in the open chat.
    pub(super) fn open_attachment_menu_bot(&mut self, bot_id: i64, cx: &mut Context<Self>) {
        let Some(chat_id) = self.session().and_then(|session| session.open_chat_id()) else {
            return;
        };
        let launch = self.attach_launch(chat_id, bot_id, cx);
        self.start_web_app(launch, cx);
    }

    /// The attachment menu bots that can open in the current chat.
    pub(super) fn attachment_menu_bots_for_open_chat(&self) -> Vec<AttachMenuEntry> {
        let Some(session) = self.session() else {
            return Vec::new();
        };
        let Some(chat_id) = session.open_chat_id() else {
            return Vec::new();
        };
        let Some(chat) = session.chats.get(&chat_id.0) else {
            return Vec::new();
        };
        let kind = match &chat.kind {
            ChatKind::Private { user_id } if Some(user_id.0) == session.my_user_id => {
                AttachChatKind::SelfChat
            }
            ChatKind::Private { .. } if session.bot_user_id_for_chat(chat_id).is_some() => {
                AttachChatKind::Bot
            }
            ChatKind::Private { .. } => AttachChatKind::User,
            ChatKind::Supergroup {
                is_channel: true, ..
            } => AttachChatKind::Channel,
            ChatKind::Secret { .. } => return Vec::new(),
            _ => AttachChatKind::Group,
        };
        let own_bot_chat = session.bot_user_id_for_chat(chat_id);
        super::attach_bots::bots_for_chat(
            &session.bots.web_apps.attachment_menu_bots,
            kind,
            own_bot_chat,
        )
        .into_iter()
        .map(|bot| AttachMenuEntry {
            bot_id: bot.bot_user_id,
            name: bot.name.clone(),
            icon_svg: session
                .attach_bot_icon_path(bot.bot_user_id)
                .and_then(super::attach_bots::icon_svg),
        })
        .collect()
    }

    /// A resolved `t.me/bot/app`, `t.me/bot?startapp` or `?startattach`
    /// link (the bot's private chat is `chat_id`).
    pub(super) fn run_web_app_link(
        &mut self,
        chat_id: ChatId,
        bot_id: i64,
        action: &DeepLinkAction,
        cx: &mut Context<Self>,
    ) -> bool {
        match action {
            DeepLinkAction::OpenWebAppLink {
                short_name,
                start_parameter,
                ..
            } => {
                let sent = self
                    .live
                    .as_mut()
                    .map(|live| live.driver.search_web_app(bot_id, short_name));
                if let Some(Ok(request)) = sent {
                    let window = self.asking_window_or_last_press();
                    self.mini_apps.flow.search(Awaited {
                        request,
                        then: PendingOpen::Link {
                            chat_id: Some(chat_id),
                            bot_id,
                            short_name: short_name.clone(),
                            start_parameter: start_parameter.clone(),
                        },
                        window,
                    });
                    self.open_box(DialogKind::WebAppConfirm);
                    self.ensure_mini_app_poll(cx);
                } else {
                    self.set_status_note(
                        StatusNote::error(tr(keys::Q_MEDIA_COULDNT_LOOK_UP_THAT_APP)),
                        cx,
                    );
                }
            }
            DeepLinkAction::OpenMainWebApp {
                start_parameter, ..
            } => {
                self.start_web_app(
                    PendingOpen::Main {
                        chat_id: Some(chat_id),
                        bot_id,
                        start_parameter: start_parameter.clone(),
                    },
                    cx,
                );
            }
            DeepLinkAction::OpenAttachmentBot { .. } => {
                // The current chat, as tdesktop's `targetChatCurrent`.
                let target = self
                    .session()
                    .and_then(|session| session.open_chat_id())
                    .unwrap_or(chat_id);
                let sent = self
                    .live
                    .as_mut()
                    .map(|live| live.driver.fetch_attachment_menu_bot(bot_id));
                if let Some(Ok(request)) = sent {
                    let window = self.asking_window_or_last_press();
                    let place = self.send_place_of(target);
                    self.mini_apps.flow.fetch_attach_bot(Awaited {
                        request,
                        then: PendingOpen::Attach {
                            chat_id: target,
                            bot_id,
                            place,
                            reply: None,
                        },
                        window,
                    });
                    self.open_box(DialogKind::WebAppConfirm);
                    self.ensure_mini_app_poll(cx);
                } else {
                    self.set_status_note(StatusNote::error(tr(keys::BOT_MENU_NOT_SUPPORTED)), cx);
                }
            }
            _ => return false,
        }
        true
    }

    fn private_chat_with(&self, user_id: i64) -> Option<ChatId> {
        self.session().and_then(|session| {
            session
                .chats
                .values()
                .find(|chat| matches!(&chat.kind, ChatKind::Private { user_id: peer } if peer.0 == user_id))
                .map(|chat| chat.id)
        })
    }

    // The open box ------------------------------------------------------------

    /// Ask first when tdesktop would (`confirmOpen`), then call TDLib.
    fn start_web_app(&mut self, open: PendingOpen, cx: &mut Context<Self>) {
        if self.live.is_none() {
            self.set_status_note(
                StatusNote::info(tr(keys::Q_MEDIA_MINI_APPS_NEED_A_TELEGRAM)),
                cx,
            );
            return;
        }
        if helper_path().is_none() {
            self.set_status_note(
                StatusNote::silent(tr(keys::Q_MEDIA_THE_MINI_APP_WINDOW_QUILL)),
                cx,
            );
            return;
        }
        let bot_id = open.bot_id();
        let verified = self
            .session()
            .and_then(|session| session.users.get(&bot_id))
            .is_some_and(|user| user.verification.is_verified);
        if trust::needs_confirmation(&self.web_app_account(), bot_id, verified, false) {
            self.mini_apps.flow.ask(WebAppConfirm::OpenTerms {
                then: open,
                request_write: false,
                allow_write: false,
            });
            self.open_box(DialogKind::WebAppConfirm);
            cx.notify();
            return;
        }
        self.request_web_app(open, false, cx);
    }

    /// The window a launch pressed now opens its app in: the chat window
    /// of the press (`None`: the main window).
    fn launch_window(&self) -> Option<quill::ids::ChatId> {
        self.asking_window().flatten()
    }

    /// The TDLib call for a launch.
    pub(in crate::ui) fn request_web_app(
        &mut self,
        open: PendingOpen,
        allow_write: bool,
        cx: &mut Context<Self>,
    ) {
        // One app at a time: a new launch replaces the open window.
        self.close_mini_app_window(cx);
        let theme = theme_params(cx);
        // The window the person pressed in: it rides with the request, so
        // the app opens there whatever pass lands the answer.
        let window = self.launch_window();
        let sent = self.live.as_mut().map(|live| match &open {
            PendingOpen::Open {
                chat_id,
                bot_id,
                url,
                source,
            } => live
                .driver
                .open_web_app(*chat_id, *bot_id, url, source.clone(), &theme, window),
            PendingOpen::Simple {
                chat_id,
                bot_id,
                url,
                button_text,
            } => live
                .driver
                .get_web_app_url(*chat_id, *bot_id, url, button_text, &theme, window),
            PendingOpen::Main {
                chat_id,
                bot_id,
                start_parameter,
            } => live.driver.get_main_web_app(
                chat_id.unwrap_or(ChatId(0)),
                *bot_id,
                start_parameter,
                &theme,
                window,
            ),
            PendingOpen::Link {
                chat_id,
                bot_id,
                short_name,
                start_parameter,
            } => live.driver.get_web_app_link_url(
                chat_id.unwrap_or(ChatId(0)),
                *bot_id,
                (short_name, start_parameter),
                allow_write,
                &theme,
                window,
            ),
            PendingOpen::Attach {
                chat_id,
                bot_id,
                place,
                reply,
            } => live.driver.open_web_app_at(
                *chat_id,
                *bot_id,
                "",
                LaunchSource::AttachmentMenu,
                (place, reply.as_ref()),
                &theme,
                window,
            ),
        });
        if let Some(Ok(_)) = sent {
            self.set_status_note(
                StatusNote::silent(tr(keys::Q_MEDIA_OPENING_THE_MINI_APP)),
                cx,
            );
            self.ensure_mini_app_poll(cx);
        } else {
            self.set_status_note(
                StatusNote::error(tr(keys::Q_MEDIA_COULDNT_OPEN_THE_MINI_APP)),
                cx,
            );
        }
    }

    /// The box's main button.
    pub(super) fn accept_web_app_confirm(&mut self, cx: &mut Context<Self>) {
        let Some(confirm) = self.mini_apps.flow.take_confirm() else {
            return;
        };
        match confirm {
            WebAppConfirm::OpenTerms {
                then,
                request_write,
                allow_write,
            } => {
                trust::mark_trusted(&self.web_app_account(), then.bot_id());
                self.request_web_app(then, request_write && allow_write, cx);
            }
            WebAppConfirm::RemoveFromMenu { bot_id, .. } => {
                let sent = self.live.as_mut().map(|live| {
                    live.driver
                        .toggle_bot_in_attachment_menu(bot_id, false, false)
                });
                if matches!(sent, Some(Ok(_))) {
                    self.close_mini_app_window(cx);
                } else {
                    self.set_status_note(
                        StatusNote::error(tr(keys::Q_MEDIA_COULDNT_REMOVE_THE_BOT_FROM)),
                        cx,
                    );
                }
            }
            WebAppConfirm::AddToMenu {
                bot,
                allow_write,
                then,
            } => {
                // The terms shown with the box count as agreed (tdesktop
                // `_disclaimerAccepted`).
                trust::mark_trusted(&self.web_app_account(), bot.bot_user_id);
                let sent = self.live.as_mut().map(|live| {
                    live.driver.toggle_bot_in_attachment_menu(
                        bot.bot_user_id,
                        true,
                        bot.request_write_access && allow_write,
                    )
                });
                if let Some(Ok(request)) = sent {
                    let window = self.asking_window_or_last_press();
                    self.mini_apps.flow.add(Awaited {
                        request,
                        then,
                        window,
                    });
                    self.ensure_mini_app_poll(cx);
                } else {
                    self.set_status_note(
                        StatusNote::error(tr(keys::Q_MEDIA_COULDNT_ADD_THE_BOT_TO)),
                        cx,
                    );
                }
            }
        }
        cx.notify();
    }

    pub(super) fn cancel_web_app_confirm(&mut self, cx: &mut Context<Self>) {
        self.mini_apps.flow.clear_confirm();
        cx.notify();
    }

    pub(super) fn set_web_app_confirm_write(&mut self, on: bool, cx: &mut Context<Self>) {
        match self.mini_apps.flow.confirm_mut() {
            Some(WebAppConfirm::OpenTerms { allow_write, .. })
            | Some(WebAppConfirm::AddToMenu { allow_write, .. }) => *allow_write = on,
            Some(WebAppConfirm::RemoveFromMenu { .. }) | None => {}
        }
        cx.notify();
    }

    pub(super) fn build_web_app_confirm_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::WebAppConfirm, |this, _, cx| {
                this.mini_apps.flow.clear_confirm();
                cx.notify();
            });
        app.update(cx, |this, cx| {
            let muted = cx.theme().muted_foreground;
            let Some(confirm) = this.mini_apps.flow.confirm().cloned() else {
                return dialog;
            };
            let bot_name = |this: &QuillApp, bot_id: i64| {
                this.session()
                    .and_then(|session| session.users.get(&bot_id))
                    .map(|user| user.display_name())
                    .unwrap_or_else(|| tr(keys::Q_MEDIA_THE_BOT).into())
            };
            let (title, lines, checkbox, action): (String, Vec<String>, Option<(bool, String)>, &str) =
                match &confirm {
                    WebAppConfirm::OpenTerms {
                        then,
                        request_write,
                        allow_write,
                    } => {
                        let name = bot_name(this, then.bot_id());
                        (
                            tr_with(keys::Q_MEDIA_OPEN_S_MINI_APP, &[("name", &name.to_string())]),
                            vec![
                                tr(keys::Q_MEDIA_BY_LAUNCHING_THIS_MINI_APP).into(),
                                tr(keys::Q_MEDIA_IT_WILL_CONNECT_TO_THE).into(),
                            ],
                            request_write.then(|| (*allow_write, tr_with(keys::URL_AUTH_ALLOW_MESSAGES, &[("bot", &name.to_string())]))),
                            tr(keys::PROFILE_OPEN_APP_SHORT),
                        )
                    }
                    WebAppConfirm::AddToMenu {
                        bot, allow_write, ..
                    } => {
                        let name = if bot.name.is_empty() {
                            bot_name(this, bot.bot_user_id)
                        } else {
                            bot.name.clone()
                        };
                        let mut lines = Vec::new();
                        if !trust::is_trusted(&this.web_app_account(), bot.bot_user_id) {
                            lines.push(
                                tr(keys::Q_MEDIA_YOU_ARE_ABOUT_TO_USE).to_string(),
                            );
                        }
                        lines.push(format!(
                            "{name} asks your permission to be added as an option to your attachment menu so you can access it from any chat."
                        ));
                        (
                            tr_with(keys::Q_MEDIA_ADD_TO_THE_ATTACHMENT_MENU, &[("name", &name.to_string())]),
                            lines,
                            bot.request_write_access
                                .then(|| (*allow_write, tr_with(keys::URL_AUTH_ALLOW_MESSAGES, &[("bot", &name.to_string())]))),
                            tr(keys::Q_MEDIA_ADD),
                        )
                    }
                    WebAppConfirm::RemoveFromMenu { name, .. } => (
                        tr(keys::Q_MEDIA_REMOVE_FROM_MENU).to_string(),
                        vec![tr_with(keys::BOT_REMOVE_FROM_MENU_SURE, &[("bot", &name.to_string())])],
                        None,
                        tr(keys::BOX_REMOVE),
                    ),
                };
            let mut body = div().flex().flex_col().gap_3();
            for line in lines {
                body = body.child(div().text_sm().text_color(muted).child(line));
            }
            if matches!(
                confirm,
                WebAppConfirm::OpenTerms { .. } | WebAppConfirm::AddToMenu { .. }
            ) {
                body = body.child(
                    Button::new("web-app-terms")
                        .label(tr(keys::PROFILE_OPEN_APP_TERMS))
                        .icon(IconName::ExternalLink)
                        .ghost()
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_link(MINI_APP_TERMS_URL, cx);
                        })),
                );
            }
            if let Some((on, label)) = checkbox {
                body = body.child(
                    Checkbox::new("web-app-allow-write")
                        .checked(on)
                        .label(label)
                        .on_click(cx.listener(|this, &on: &bool, window, cx| {
                            this.set_web_app_confirm_write(on, cx);
                            window.refresh();
                        })),
                );
            }
            let body = body.into_any_element();
            let footer = div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("web-app-cancel")
                        .label(tr(keys::CANCEL))
                        .ghost()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.cancel_web_app_confirm(cx);
                            this.close_kit_dialog_if_done(DialogKind::WebAppConfirm, window, cx);
                        })),
                )
                .child(
                    Button::new("web-app-accept")
                        .label(action)
                        .primary()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.accept_web_app_confirm(cx);
                            this.close_kit_dialog_if_done(DialogKind::WebAppConfirm, window, cx);
                        })),
                );
            dialog
                .overlay(true)
                .title(super::shell::dialog_title(title))
                .content(super::shell::scrollable_dialog_content({
                    let body = Rc::new(Cell::new(Some(body)));
                    move |content, _, _| {
                        let body = body.take().unwrap_or_else(|| div().into_any_element());
                        content.child(body)
                    }
                }))
                .footer(footer)
                .on_close(on_close)
        })
    }

    // The window ----------------------------------------------------------------
}

fn bottom_button(setup: quill::web_app::bridge::ButtonSetup) -> BottomButton {
    BottomButton {
        visible: setup.visible,
        active: setup.active,
        text: setup.text,
        color: setup.color.unwrap_or_default(),
        text_color: setup.text_color.unwrap_or_default(),
        progress: setup.progress,
        shine: setup.shine,
        position: setup.position,
    }
}

mod awaited;
mod emoji_status;
mod helper_pipe;
mod inline_results_button;
mod invoice;
mod launch_flow;
mod mini_app_poll;
mod phone;
mod popups;
mod render_actions;
mod spawn_mini_app_window;
mod window;

crate::ui::shell::register_dialogs! {
    /// Mini apps: the first-open terms box / add to the attachment menu.
    WebAppConfirm => DialogSpec::new(
        2550,
        |app| app.mini_apps.flow.confirm().is_some(),
        QuillApp::build_web_app_confirm_dialog,
    )
    .close(|app, _, cx| { app.mini_apps.flow.clear_confirm(); cx.notify(); }),
}

#[cfg(test)]
mod tests {
    // No `super::*`: the kit's glob brings its own `test` attribute.
    use super::hsla_rgb;
    use quill::web_app::theme::Rgb;

    #[test]
    fn colors_convert_to_rgb_bytes() {
        assert_eq!(hsla_rgb(gpui_kit::white()), Rgb(255, 255, 255));
        assert_eq!(hsla_rgb(gpui_kit::black()), Rgb(0, 0, 0));
    }
}
