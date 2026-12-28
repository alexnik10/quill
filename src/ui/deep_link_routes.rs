//! UI side of the typed deep links (`parity:deeplink-internal-link-type`):
//! what happens once `getInternalLinkType` has been routed
//! (`deep_link_types::route`). The share chooser, the sticker set preview
//! hand-off, the settings pages and the proxy confirmation.
#![deny(clippy::indexing_slicing)]
use super::app::QuillApp;
use super::links_state::PendingOpen;
use super::navigation::NavigationAction;
use super::shell::{DialogKind, QuillShell};
use super::*;
use crate::ui::gift_market_state::OpeningFrom;
use crate::ui::playback_state::MediaSeek;
use crate::ui::status_note::StatusNote;
use gpui_kit::component::button::*;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::theme::ActiveTheme;
use gpui_kit::*;
use quill::deep_link_types::{DeepLinkUi, SettingsTarget};
use quill::ids::{ChatId, MessageId};
use quill::lang::{keys, tr};
use quill::state::DeepLinkAction;
use std::time::Duration;

/// How many chats the share chooser lists.
const SHARE_CHOICES: usize = 14;
/// How long to wait for a linked message to load before giving up on its
/// media timestamp.
const SEEK_WAIT: Duration = Duration::from_secs(12);

/// The navigation a settings link opens, `None` for the settings list.
fn settings_action(target: SettingsTarget) -> Option<NavigationAction> {
    match target {
        SettingsTarget::Appearance => Some(NavigationAction::Appearance),
        SettingsTarget::ChatFolders => Some(NavigationAction::ChatFolders),
        SettingsTarget::DataAndStorage => Some(NavigationAction::Storage),
        SettingsTarget::Devices => Some(NavigationAction::Sessions),
        SettingsTarget::EditProfile => Some(NavigationAction::Profile),
        SettingsTarget::Notifications => Some(NavigationAction::Notifications),
        SettingsTarget::PrivacyAndSecurity => Some(NavigationAction::Privacy),
        SettingsTarget::Contacts => Some(NavigationAction::ContactsSettings),
        SettingsTarget::Calls => Some(NavigationAction::CallSettings),
        SettingsTarget::NewGroup => Some(NavigationAction::Group),
        SettingsTarget::NewChannel => Some(NavigationAction::Channel),
        SettingsTarget::SavedMessages => Some(NavigationAction::Saved),
        SettingsTarget::Premium => Some(NavigationAction::Premium),
        SettingsTarget::Language => Some(NavigationAction::Language),
        SettingsTarget::PeerColor(_)
        | SettingsTarget::QrCode
        | SettingsTarget::ChangePhone
        | SettingsTarget::Passkeys
        | SettingsTarget::TwoStepVerification
        | SettingsTarget::LoginEmail
        | SettingsTarget::Root
        | SettingsTarget::Unsupported
        | SettingsTarget::PrivacyPolicy => None,
    }
}

/// Whether the typed link `ui` opens in the main window whichever window
/// it was clicked in: a settings page (the settings live there). Its boxes
/// (the QR code, the phone change, the name color) show where it was
/// clicked.
pub(super) fn opens_in_main_window(ui: &DeepLinkUi) -> bool {
    matches!(ui, DeepLinkUi::Oauth { .. })
        || matches!(
            ui,
            DeepLinkUi::Settings(target)
                if !matches!(
                    target,
                    SettingsTarget::ChangePhone
                        | SettingsTarget::QrCode
                        | SettingsTarget::PeerColor(_)
                )
        )
}

impl QuillApp {
    /// Render-time half of a `DeepLinkState::Ui` route (needs the `Window`).
    pub(super) fn run_deep_link_ui(
        &mut self,
        ui: DeepLinkUi,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ui {
            // Per-window boxes: into the state of the window that asked.
            DeepLinkUi::StickerSet { set_id } => {
                self.in_asking_window(cx, |app, cx| app.view_message_sticker_set(set_id, cx));
            }
            DeepLinkUi::Share { text } => {
                self.in_asking_window(cx, |app, _| app.share.link_text = Some(text));
                self.set_note(StatusNote::silent(tr(
                    keys::Q_MISC_CHOOSE_A_CHAT_TO_SHARE_2,
                )));
            }
            DeepLinkUi::Proxy { link } => {
                if !self.handle_proxy_link(&link, cx) {
                    self.message_ui.deep_link_info =
                        Some(tr(keys::Q_MISC_THIS_PROXY_LINK_IS_NOT).into());
                }
            }
            DeepLinkUi::FolderInvite { link } => self.open_folder_invite(link, cx),
            DeepLinkUi::ConferenceCall { link } => {
                self.call_boxes.conference_link = Some(link);
                self.open_box(DialogKind::ConferenceLink);
                cx.notify();
            }
            DeepLinkUi::Background { name } => self.open_background_link(name, cx),
            DeepLinkUi::TextCompositionStyle { name } => {
                self.open_ai_style_preview(name, window, cx);
            }
            DeepLinkUi::GiftCode { code } => self.open_gift_code_link(code, cx),
            DeepLinkUi::GiftAuction { auction_id } => {
                self.open_gift_auction(0, &auction_id, OpeningFrom::Elsewhere, cx);
            }
            DeepLinkUi::LanguagePack { id } => self.open_language_pack_link(id, cx),
            DeepLinkUi::Invoice { name } => self.open_invoice_link(&name, window, cx),
            DeepLinkUi::InstantView { url, fallback } => {
                self.open_instant_view_link(&url, &fallback, cx)
            }
            // Straight to the browser: `open_link` would route it back here.
            DeepLinkUi::Browser { url } => {
                self.open_web_link(&url, tr(keys::Q_CHAT_COULD_NOT_OPEN_LINK), cx);
            }
            DeepLinkUi::Oauth { url } => {
                self.open_oauth_url(&url, cx);
            }
            DeepLinkUi::Settings(SettingsTarget::Passkeys) => {
                self.open_settings(Some(quill::settings_catalog::Page::Privacy), cx);
                self.open_passkeys(cx);
            }
            DeepLinkUi::Settings(SettingsTarget::TwoStepVerification) => {
                self.open_settings(Some(quill::settings_catalog::Page::Privacy), cx);
                self.open_twofa(cx);
            }
            DeepLinkUi::Settings(SettingsTarget::LoginEmail) => {
                self.open_settings(Some(quill::settings_catalog::Page::Privacy), cx);
                self.open_twofa_login_email(window, cx);
            }
            DeepLinkUi::Settings(SettingsTarget::ChangePhone) => self.open_change_phone_dialog(cx),
            DeepLinkUi::Settings(SettingsTarget::QrCode) => self.open_own_qr_box(cx),
            DeepLinkUi::Settings(SettingsTarget::PeerColor(tab)) => {
                self.open_peer_color_dialog(tab, cx);
            }
            DeepLinkUi::Settings(target) => {
                match settings_action(target) {
                    Some(action) => self.navigate(action, window, cx),
                    None => self.open_settings(None, cx),
                }
                if target == SettingsTarget::Unsupported {
                    self.set_note(StatusNote::silent(tr(
                        keys::Q_MISC_THAT_SETTINGS_PAGE_ISNT_SUPPORTED,
                    )));
                }
            }
        }
        cx.notify();
    }

    /// `t.me/iv?url=`: the page in the Instant View reader, or its
    /// fallback in the browser when TDLib has no Instant View for it.
    fn open_instant_view_link(&mut self, url: &str, fallback: &str, cx: &mut Context<Self>) {
        let requested = self.live.as_mut().is_some_and(|live| {
            matches!(
                live.driver.open_instant_view(url),
                quill::connect::InstantViewOutcome::Requested
            )
        });
        if requested {
            self.set_note(StatusNote::silent(tr(keys::Q_CHAT_LOADING_INSTANT_VIEW)));
        } else if !fallback.is_empty() {
            self.open_web_link(fallback, tr(keys::Q_CHAT_COULD_NOT_OPEN_LINK), cx);
        }
    }

    /// Chat picked in the share chooser: open it with the text in the
    /// composer. Never sent; the user confirms (tdesktop `shareUrl`).
    /// It opens as a link clicked in the window of the chooser: a chat
    /// with no window comes up in the main window, which comes forward.
    pub(super) fn choose_share_chat(&mut self, chat_id: ChatId, cx: &mut Context<Self>) {
        if let Some(text) = self.share.link_text.take() {
            let asker = self.asking_window().flatten();
            self.hold_resolved_link(
                super::links_state::ResolvedStep::Open(PendingOpen::user(
                    chat_id,
                    DeepLinkAction::ShareDraft { text },
                )),
                asker,
                cx,
            );
        }
        self.qr_share_chosen(chat_id, cx);
        cx.notify();
    }

    fn cancel_share_link(&mut self, cx: &mut Context<Self>) {
        self.share.link_text = None;
        self.qr_share_cancelled(cx);
        cx.notify();
    }

    /// Prefill the composer of the chat a link just opened. Existing
    /// unsent text stays: the link's text is appended on a new line.
    pub(super) fn prefill_link_draft(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if text.is_empty() {
            return;
        }
        let current = self.composer_markup(cx);
        let value = if current.trim().is_empty() {
            text.to_string()
        } else {
            format!("{current}\n{text}")
        };
        self.set_composer_markup(&value, window, cx);
    }

    /// Wait for the linked message of `chat_id` to load, then seek `seconds`
    /// into its media; give up after [`SEEK_WAIT`].
    fn begin_media_seek(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        seconds: i32,
        cx: &mut Context<Self>,
    ) {
        // The seek is the account's (`playback`), not a chat window's: the timer
        // must outlive the window the link finished in.
        let give_up = self.spawn_screen(cx, async move |this, cx| {
            cx.background_executor().timer(SEEK_WAIT).await;
            let _ = this.update(cx, |this, _| this.playback.media_seek = MediaSeek::Idle);
        });
        self.playback.media_seek = MediaSeek::Seeking {
            target: quill::ids::ChatMessage::new(chat_id, message_id),
            seconds,
            _give_up: give_up,
        };
        quill::wake::UPDATES.poke();
    }

    /// Seek a linked media timestamp once the message has loaded.
    pub(super) fn tick_media_seek(&mut self, cx: &mut Context<Self>) {
        let MediaSeek::Seeking {
            target, seconds, ..
        } = &self.playback.media_seek
        else {
            return;
        };
        let (chat_id, message_id, seconds) = (target.chat, target.message, *seconds);
        // The reader left the chat before the message loaded: nothing is
        // played or opened over the chat they moved to.
        if !self
            .session()
            .is_some_and(|session| session.chat_is_shown(chat_id))
        {
            self.playback.media_seek = MediaSeek::Idle;
            return;
        }
        let loaded = self.session().is_some_and(|session| {
            session
                .histories
                .get(&chat_id.0)
                .is_some_and(|history| history.messages.contains_key(&message_id.0))
        });
        if loaded {
            self.playback.media_seek = MediaSeek::Idle;
            // The poll runs this: the seek is the window's that shows the
            // chat, with its state in place, and so is a link it opens.
            let window = self.window_showing(chat_id);
            self.in_window_scope(window, cx, |this, cx| {
                this.as_asked_by(window, |this| {
                    this.seek_media_timestamp(chat_id, message_id, seconds, cx);
                });
            });
        }
    }

    /// Chat-open extras for the typed links: draft prefill, linked
    /// message, thread and media timestamp.
    pub(super) fn finish_typed_link(
        &mut self,
        chat_id: ChatId,
        action: &DeepLinkAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            DeepLinkAction::OpenPublicChatDraft { draft, .. }
            | DeepLinkAction::OpenUserDraft { draft, .. } => {
                self.prefill_link_draft(draft, window, cx);
            }
            DeepLinkAction::ShareDraft { text } => {
                self.prefill_link_draft(text, window, cx);
                self.attach_shared_qr_card(chat_id, cx);
            }
            DeepLinkAction::OpenVideoChat {
                invite_hash,
                live_stream,
                ..
            } => self.offer_call_link(chat_id, invite_hash, *live_stream, cx),
            DeepLinkAction::OpenChatById {
                message_id,
                media_timestamp,
                thread_id,
                ..
            } => {
                if let Some(seconds) = media_timestamp
                    && *message_id > 0
                {
                    self.begin_media_seek(chat_id, MessageId(*message_id), *seconds, cx);
                }
                if let Some(thread) = thread_id {
                    let comment =
                        (*message_id > 0 && message_id != thread).then_some(MessageId(*message_id));
                    self.open_thread_view_at(chat_id, MessageId(*thread), comment, window, cx);
                }
            }
            _ => {}
        }
    }

    pub(super) fn build_deep_link_share_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::DeepLinkShare, |this, _, cx| {
                this.cancel_share_link(cx);
            });
        app.update(cx, |this, cx| {
            let text = this.share.link_text.clone().unwrap_or_default();
            let choices: Vec<(ChatId, String)> = this
                .session()
                .map(|session| {
                    session
                        .forward_destinations("")
                        .into_iter()
                        .take(SHARE_CHOICES)
                        .map(|chat| (chat.id, chat.title.clone()))
                        .collect()
                })
                .unwrap_or_default();
            let mut list = div().flex().flex_col().gap_1();
            if choices.is_empty() {
                list = list.child(
                    div()
                        .text_sm()
                        .text_color(text_muted())
                        .child(tr(keys::Q_MISC_NO_CHATS_LOADED_YET)),
                );
            }
            for (id, title) in choices {
                list = list.child(
                    Button::new(SharedString::from(format!("share-link-{}", id.0)))
                        .label(title)
                        .ghost()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.choose_share_chat(id, cx);
                            this.close_kit_dialog_if_done(DialogKind::DeepLinkShare, window, cx);
                        })),
                );
            }
            let body = div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .p_2()
                        .rounded_md()
                        .bg(cx.theme().muted.opacity(0.5))
                        .text_sm()
                        .child(text),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(text_muted())
                        .child(tr(keys::Q_MISC_THE_TEXT_GOES_INTO_THE)),
                )
                .child(list)
                .into_any_element();
            let footer = div().flex().justify_end().gap_2().child(
                Button::new("share-link-cancel")
                    .label(tr(keys::CANCEL))
                    .ghost()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.cancel_share_link(cx);
                        this.close_kit_dialog_if_done(DialogKind::DeepLinkShare, window, cx);
                    })),
            );
            dialog
                .overlay(true)
                .title(crate::ui::shell::dialog_title(tr(keys::Q_MISC_SHARE_TO)))
                .content(crate::ui::shell::one_shot_dialog_content(body))
                .footer(footer)
                .on_close(on_close)
        })
    }
}

crate::ui::shell::register_dialogs! {
    /// `msg` / `msg_url` share link: the chat chooser.
    DeepLinkShare => DialogSpec::new(
        2900,
        |app| app.share.link_text.is_some(),
        QuillApp::build_deep_link_share_dialog,
    )
    .per_window()
    .close(|app, _, cx| app.cancel_share_link(cx)),
}

#[cfg(test)]
mod routes_tests {
    use super::settings_action;
    use quill::deep_link_types::SettingsTarget;

    #[test]
    fn every_settings_target_names_its_page_or_the_list() {
        assert!(settings_action(SettingsTarget::Appearance).is_some());
        assert!(settings_action(SettingsTarget::PrivacyAndSecurity).is_some());
        assert!(settings_action(SettingsTarget::Devices).is_some());
        assert!(settings_action(SettingsTarget::Root).is_none());
        assert!(settings_action(SettingsTarget::Unsupported).is_none());
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "deep_link_routes_tests.rs"]
mod seek_tests;
