//! Screenshot demos: security.
#![deny(clippy::indexing_slicing)]

use crate::ui::app::QuillApp;
use crate::ui::demo::{demo_sessions, demo_storage_stats};
use crate::ui::screenshot_demo::{DemoSpec, register_demos};
use crate::ui::status_note::StatusNote;
use crate::ui::*;
use gpui_kit::*;
use quill::ids::ChatId;
use quill::settings::ThemeChoice;
use quill::state::fetch::Fetch;
use std::sync::atomic::Ordering;

register_demos![
    DemoSpec::chats(
        "ready-marketplace-gift",
        "screenshot demo — collectible gift quote (no purchase)"
    )
    .setup(QuillApp::demo_ready_marketplace_gift),
    // Slice A3: Active Sessions overlay (injected, no live Telegram) —
    // fixture `getActiveSessions` sessions (current device + two other
    // sessions + one incomplete login attempt), dialog open.
    DemoSpec::chats(
        "ready-sessions",
        "screenshot demo — active sessions (injected, no live Telegram)"
    )
    .setup(QuillApp::demo_ready_sessions),
    // Appearance dialog with the Spelling / Check spelling row visible.
    DemoSpec::chat_list("ready-spellcheck-toggle").setup(QuillApp::demo_appearance),
    // Appearance dialog for the "Open Telegram links with Quill" row.
    // `QUILL_DEMO_LINK_HANDLER=checking` pins the first-read state;
    // otherwise the real read runs. `QUILL_DEMO_THEME=dark` for dark.
    DemoSpec::chat_list("ready-link-handler-row").setup(QuillApp::demo_link_handler_row),
    // Phase S2: storage-usage overlay (injected, no live Telegram) —
    // fixture `getStorageStatistics` stats with the "Secret media and
    // files" category, dialog open.
    DemoSpec::chats(
        "ready-storage-usage",
        "screenshot demo — data & storage (injected, no live Telegram)"
    )
    .setup(QuillApp::demo_ready_storage_usage),
    DemoSpec::chat_list("ready-oauth").setup(|app, _, cx| app.demo_oauth(false, false, cx)),
    DemoSpec::chat_list("ready-oauth-match-code")
        .setup(|app, _, cx| app.demo_oauth(true, false, cx)),
    DemoSpec::chat_list("ready-oauth-ton").setup(|app, _, cx| app.demo_oauth(false, true, cx)),
    DemoSpec::chat_list("ready-twofa-recovery").setup(QuillApp::demo_twofa_recovery_verified),
    DemoSpec::chat_list("ready-login-email-required").setup(QuillApp::demo_login_email_required),
];

impl QuillApp {
    fn demo_ready_marketplace_gift(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = self.demo_session.as_mut()
            && let Some(quote) = quill::marketplace::GiftQuote::parse(
                &serde_json::json!({"name":"PlushPepe-123","title":"Plush Pepe","resale_parameters":{"star_count":25,"gram_cent_count":0,"gram_only":false}}),
            )
        {
            session.payments.gift_text_length_max = Some(128);
            session.payments.marketplace_gift = Some(quill::marketplace::GiftPurchase {
                chat_id: ChatId(11),
                recipient: quill::telegram::envelope::MessageSender::User { user_id: 11 },
                recipient_name: "Demo chat A".into(),
                requested_name: quote.name.clone(),
                asked: quill::ids::RequestId(1),
                stage: quill::marketplace::GiftPurchaseStage::Quoted {
                    price: quote.stars,
                    quote,
                    note: Some("Injected quote — no purchase is sent in this demo.".into()),
                },
            });
        }
        self.payments
            .marketplace_name_input
            .update(cx, |input, cx| input.set_value("PlushPepe-123", window, cx));
        self.payments
            .marketplace_comment_input
            .update(cx, |input, cx| {
                input.set_value("A little gift for you 🎁", window, cx)
            });
        self.payments.marketplace.open_for(ChatId(11), false);
        self.payments.marketplace.asked(quill::ids::RequestId(1));
    }

    pub(crate) fn demo_ready_sessions(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        // Slice A3: Active Sessions fixture — fixture sessions (current
        // device, two other sessions, one incomplete login attempt) with
        // the overlay open (injected, no live Telegram).
        if let Some(session) = self.demo_session.as_mut() {
            self.demo_ui.seq.store(session.last_seq, Ordering::SeqCst);
            session.settings.sessions = Fetch::Ready(demo_sessions());
        }
        self.open_sessions(cx);
        if std::env::var_os("QUILL_DEMO_DEVICE_LINK").is_some() {
            self.privacy.device_link = crate::ui::device_qr::DeviceLink::Confirm(
                zeroize::Zeroizing::new("tg://login?token=AQID".into()),
            );
        }
        self.set_note(StatusNote::silent("screenshot demo — active sessions"));
    }

    pub(crate) fn demo_ready_storage_usage(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Slice S4: Data & Storage fixture — fixture stats (including the
        // secret category and per-chat rows) plus seeded per-network
        // download settings, with the dialog open (injected, no live
        // Telegram).
        if let Some(session) = self.demo_session.as_mut() {
            self.demo_ui.seq.store(session.last_seq, Ordering::SeqCst);
            session.settings.storage_stats.succeed(demo_storage_stats());
            session.settings.data_storage = demo_data_storage_prefs();
            session.settings.storage_clear = quill::state::StorageClear::Freed(54_525_952);
        }
        self.open_settings(Some(quill::settings_catalog::Page::DataStorage), cx);
        self.set_note(StatusNote::silent("screenshot demo — data & storage"));
    }

    fn demo_link_handler_row(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.appearance.theme = if std::env::var("QUILL_DEMO_THEME").as_deref() == Ok("dark") {
            ThemeChoice::Dark
        } else {
            ThemeChoice::Light
        };
        let checking = std::env::var("QUILL_DEMO_LINK_HANDLER").as_deref() == Ok("checking");
        quill::link_handler::demo_pin(if checking {
            quill::link_handler::DemoPin::Unread
        } else {
            quill::link_handler::DemoPin::Off
        });
        self.open_settings_on(quill::settings_catalog::Page::System, cx);
        self.set_note(StatusNote::silent("screenshot demo — default app row"));
    }

    fn demo_appearance(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        // Settings → Appearance: the Appearance page over the
        // ReadyChats fixture (injected, no live Telegram). Non-default
        // values so the screenshot shows the slice live: dark theme,
        // blue accent, dark wallpaper, 16px message text. They are only
        // in-memory for the demo — `apply_appearance` (end of this fn)
        // picks them up; nothing is persisted.
        self.chat_prefs.spellcheck_enabled = true;
        // stories-high-contrast: `QUILL_DEMO_THEME=high-contrast`
        // captures the dialog with the HC theme selected.
        self.appearance.theme = match std::env::var("QUILL_DEMO_THEME").as_deref() {
            Ok("high-contrast") => ThemeChoice::HighContrast,
            Ok("light") => ThemeChoice::Light,
            _ => ThemeChoice::Dark,
        };
        self.appearance.accent_rgb = 0x2f81f7;
        self.appearance.wallpaper = quill::settings::WallpaperSource::Color(0x0e1621);
        self.appearance.font_size_px = 16;
        self.open_settings_on(quill::settings_catalog::Page::Appearance, cx);
        self.set_note(StatusNote::silent("screenshot demo — appearance settings"));
    }

    pub(crate) fn apply_demo_matrix_env(&mut self, cx: &mut Context<Self>) {
        match std::env::var("QUILL_DEMO_THEME").as_deref() {
            Ok("dark") => {
                self.appearance.theme = ThemeChoice::Dark;
                self.appearance.auto_night = quill::settings::AutoNight::Off;
            }
            Ok("light") => {
                self.appearance.theme = ThemeChoice::Light;
                self.appearance.auto_night = quill::settings::AutoNight::Off;
            }
            _ => {}
        }
        let mut sidebar_changed = false;
        if std::env::var("QUILL_DEMO_MATRIX").as_deref() == Ok("floating-glass-compact") {
            self.appearance.density = quill::density::Density::Compact;
            self.appearance.material = quill::glass::Material::Glass;
            self.appearance.glassiness =
                quill::glass::GlassCoverage::Notch(quill::glass::Glassiness::Full);
            self.appearance.folder_tabs_view = quill::folder_icons::FolderTabsView::Left;
            sidebar_changed = true;
        }
        match std::env::var("QUILL_DEMO_DENSITY").as_deref() {
            Ok("compact") => {
                self.appearance.density = quill::density::Density::Compact;
                sidebar_changed = true;
            }
            Ok("standard") => {
                self.appearance.density = quill::density::Density::Standard;
                sidebar_changed = true;
            }
            _ => {}
        }
        match std::env::var("QUILL_DEMO_GLASS").as_deref() {
            Ok("on") => {
                self.appearance.material = quill::glass::Material::Glass;
                self.appearance.glassiness =
                    quill::glass::GlassCoverage::Notch(quill::glass::Glassiness::Full);
                sidebar_changed = true;
            }
            Ok("off") => {
                self.appearance.material = quill::glass::Material::Solid;
                sidebar_changed = true;
            }
            _ => {}
        }
        match std::env::var("QUILL_DEMO_FOLDER_RAIL").as_deref() {
            Ok("left") => {
                self.appearance.folder_tabs_view = quill::folder_icons::FolderTabsView::Left;
                sidebar_changed = true;
            }
            Ok("top") => {
                self.appearance.folder_tabs_view = quill::folder_icons::FolderTabsView::Top;
                sidebar_changed = true;
            }
            _ => {}
        }
        if sidebar_changed {
            self.notify_sidebar(cx);
        }
    }

    fn demo_oauth(&mut self, match_code_first: bool, request_ton: bool, cx: &mut Context<Self>) {
        self.apply_demo_matrix_env(cx);
        if let Some(session) = self.demo_session.as_mut() {
            let info = quill::oauth::OauthLinkInfo {
                user_id: 1,
                url: "https://t.me/oauth?client=demo".into(),
                domain: "docs.example.org".into(),
                from_app: request_ton,
                verified_app_name: if request_ton {
                    "TonWeb Studio".into()
                } else {
                    String::new()
                },
                bot_user_id: 777,
                request_write_access: true,
                request_phone_number_access: true,
                request_ton_wallet_access: request_ton,
                browser: "Safari 19.2".into(),
                platform: "macOS".into(),
                ip_address: "198.51.100.42".into(),
                location: "Amsterdam, Netherlands".into(),
                match_code_first,
                match_codes: if match_code_first {
                    vec!["🦊".into(), "🚀".into(), "🍀".into(), "🌊".into()]
                } else {
                    Vec::new()
                },
            };
            let req = quill::ids::RequestId(700);
            session.auth_state.oauth.begin_load(
                info.url.clone(),
                info.display_target(),
                info.location.clone(),
                req,
            );
            session.auth_state.oauth.info_received(Some(req), info);
        }
        self.set_note(StatusNote::silent("screenshot demo — telegram oauth"));
        cx.notify();
    }

    fn demo_twofa_recovery_verified(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_demo_matrix_env(cx);
        self.open_settings(Some(quill::settings_catalog::Page::Privacy), cx);
        self.open_twofa(cx);
        self.goto_twofa_view(TwofaView::Recover, window, cx);
        if let Some(session) = self.demo_session.as_mut() {
            session.auth_state.password_state =
                quill::state::PasswordCache::Fresh(quill::telegram::envelope::PasswordState {
                    has_password: true,
                    password_hint: "favorite tea".into(),
                    has_recovery_email_address: true,
                    pending_email: None,
                    has_passport_data: false,
                    login_email_address_pattern: String::new(),
                    pending_reset_date: 0,
                });
            session.auth_state.twofa_flow =
                quill::state::TwofaFlow::RecoveryCodeVerified("a***@example.com".into());
        }
        self.twofa
            .code
            .update(cx, |input, cx| input.set_value("731904", window, cx));
        self.set_note(StatusNote::silent(
            "screenshot demo — 2FA recovery verified",
        ));
        cx.notify();
    }

    fn demo_login_email_required(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.apply_demo_matrix_env(cx);
        if let Some(session) = self.demo_session.as_mut() {
            session.auth_state.login_email_requirement =
                quill::state::LoginEmailRequirement::Required;
            session.auth_state.password_state =
                quill::state::PasswordCache::Fresh(quill::telegram::envelope::PasswordState {
                    has_password: true,
                    password_hint: String::new(),
                    has_recovery_email_address: true,
                    pending_email: None,
                    has_passport_data: false,
                    login_email_address_pattern: String::new(),
                    pending_reset_date: 0,
                });
        }
        self.open_settings(Some(quill::settings_catalog::Page::Privacy), cx);
        self.set_note(StatusNote::silent("screenshot demo — login email required"));
        cx.notify();
    }
}
