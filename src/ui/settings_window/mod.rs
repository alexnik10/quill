//! The settings window: it covers the chat list and the chat while open,
//! with the page list on the left and one page on the right. Pages come
//! from `quill::settings_catalog`; under `NARROW` the list is a screen of
//! its own and a page opens over it with a back arrow.
#![deny(clippy::indexing_slicing)]

mod account;
mod agent_access;
mod agent_activity;
mod agent_activity_demo;
mod agent_command;
mod agent_grants;
mod agent_grants_demo;
mod agent_page;
mod agent_switch;
mod agent_tools;
mod agent_window;
mod arrival;
mod log_out;
mod nav;
mod notifications;
mod pages;
mod privacy;
pub(in crate::ui) mod rows;
mod search;
mod sidebar;
mod view_scroll;
mod views;

pub(in crate::ui) use agent_page::AgentPageUi;
pub(in crate::ui) use arrival::Arrival;
pub(in crate::ui) use nav::SettingsNav;
pub(in crate::ui) use search::SettingsSearch;
pub(in crate::ui) use view_scroll::ViewScroll;
pub(in crate::ui) use views::VIEW_LAYER;

use super::actions::{CancelSearch, OpenChatSearch, OpenSearch};
use super::app::QuillApp;
use crate::ui::scroll_bar::ScrollBarred as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::settings_catalog::Page;
use quill::state::fetch::Fetch;
use quill::telegram::requests_privacy::PrivacySettingKey;

/// Below this window width the page list and a page take turns.
const NARROW: f32 = 720.;
/// The readable width of a page's column.
const PAGE_WIDTH: f32 = 640.;

/// A page reached from a row of another page, with a back arrow to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SubPage {
    /// Advanced → Experimental settings.
    Experimental,
    /// About → Ask a Question.
    AskQuestion,
}

impl SubPage {
    fn parent(self) -> Page {
        match self {
            SubPage::Experimental => Page::Advanced,
            SubPage::AskQuestion => Page::About,
        }
    }
}

impl QuillApp {
    /// Open the settings window, on `page` when given (else where it was).
    /// The one way Settings opens. Only the main window draws it, so from
    /// a chat window (its menu, a box it draws, a link in it) the page
    /// opens there, brought forward, not unseen behind the chat window.
    pub(super) fn open_settings(&mut self, page: Option<Page>, cx: &mut Context<Self>) {
        if quill::agent::ui_driver::guard::refuse_hard_if_injecting(
            quill::agent::ui_driver::guard::HardSurface::Settings,
        ) {
            return;
        }
        if self.hand_to_main_window(cx, move |app, _, cx| {
            app.open_settings(page, cx);
            cx.notify();
        }) {
            return;
        }
        self.settings.nav = self.settings.nav.opened();
        if let Some(page) = page {
            self.switch_settings_page(page, cx);
        }
        // The next pass sends the grams balance probe, which waits for Settings.
        quill::wake::UPDATES.poke();
    }

    /// Open Settings on `page`, landed on the row `target` (a settings
    /// catalog id): centered, with the fading accent wash a search result
    /// gets. From a chat window it opens in the main window, as Settings does.
    pub(in crate::ui) fn open_settings_at(
        &mut self,
        page: Page,
        target: &'static str,
        cx: &mut Context<Self>,
    ) {
        if quill::agent::ui_driver::guard::refuse_hard_if_injecting(
            quill::agent::ui_driver::guard::HardSurface::Settings,
        ) {
            return;
        }
        if self.hand_to_main_window(cx, move |app, _, cx| {
            app.open_settings_at(page, target, cx);
            cx.notify();
        }) {
            return;
        }
        self.open_settings(None, cx);
        self.show_settings_page(page, cx);
        self.settings.arrival = Some(Arrival::new(target, cx.background_executor().now()));
    }

    /// The one way Settings closes: the page on screen is left, so what it
    /// opened over Settings (Log out?, the privacy rule editor) goes with it.
    pub(super) fn close_settings(&mut self) {
        self.leave_settings_page(self.shown_settings_page());
        self.settings.search.close();
        self.settings.page_scroll.set_offset(point(px(0.), px(0.)));
        self.preferences.app_theme.editor_read = None;
        self.settings.nav = SettingsNav::Closed;
    }

    pub(super) fn show_settings_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.settings.nav = self.settings.nav.without_sub();
        self.switch_settings_page(page, cx);
        cx.notify();
    }

    /// The one way a page changes: the old page lets go of its drafts and
    /// pickers, the new one asks for what it shows.
    fn switch_settings_page(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.settings.page() == Some(page) {
            return;
        }
        self.leave_settings_page(self.shown_settings_page());
        self.settings.page_scroll.set_offset(point(px(0.), px(0.)));
        self.settings.nav = self.settings.nav.on_page(page);
        self.arrive_settings_page(page, cx);
    }

    /// What a page asks for each time it is entered. A search result for the
    /// page already shown runs this too, after the page let go of its drafts.
    pub(super) fn arrive_settings_page(&mut self, page: Page, cx: &mut Context<Self>) {
        match page {
            Page::Notifications => self.fetch_notification_settings(),
            // tdesktop asks for the passkeys whenever the screen opens.
            Page::Privacy => {
                self.request_passkeys();
                self.check_login_email_required();
                self.fetch_privacy();
            }
            Page::Devices => self.fetch_sessions(),
            Page::Connection => self.fetch_proxy_list(),
            Page::DataStorage => self.arrive_data_storage(),
            // A box left from another account's visit (a switch leaves no
            // page) goes: the next render makes a fresh one, which asks
            // this account's TDLib for its packs.
            Page::Language => self.leave_language_settings(),
            Page::System => quill::link_handler::read_now(),
            Page::Calls => self.fetch_call_settings(),
            Page::Chats => {
                self.settings.quick_reactions.forget_pointer();
                self.retry_reaction_art();
            }
            Page::Appearance => {
                self.retry_failed_wallpapers();
                self.ask_for_wallpapers(cx);
            }
            _ => {}
        }
    }

    /// The Calls page's own data: who can call and peer-to-peer (the rules
    /// Privacy shows too) and the auto-download settings "Use less data for
    /// calls" changes. It was drawn as loading until another screen asked.
    fn fetch_call_settings(&mut self) {
        if let Some(live) = self.live.as_mut() {
            for key in [PrivacySettingKey::AllowCalls, PrivacySettingKey::PeerToPeer] {
                let _ = live.driver.fetch_privacy_rules(key);
            }
            let _ = live.driver.fetch_auto_download_presets();
            // The "Accept calls on this device" row reads the sessions.
            let _ = live.driver.maybe_fetch_active_sessions();
        }
    }

    /// The page a wide window shows: Account until one is chosen. Leaving
    /// it on a narrow window, which shows the list then, drops nothing.
    fn shown_settings_page(&self) -> Page {
        self.settings.page().unwrap_or(Page::Account)
    }

    /// What a page opened over Settings goes when the page does.
    pub(super) fn leave_settings_page(&mut self, page: Page) {
        // The place a search result sent to goes with the page it was on: no
        // wash or animation tick is left waiting for a row that is gone.
        self.settings.arrival = None;
        self.settings.view_scroll = Default::default();
        match page {
            Page::Account => self
                .settings
                .set_box(crate::ui::settings_state::SettingsBox::LogOut, false),
            Page::Privacy => self.leave_privacy(),
            Page::Notifications => self.leave_notification_settings(),
            Page::Language => self.leave_language_settings(),
            Page::Chats => self.settings.quick_reactions.forget_pointer(),
            Page::Devices => self.leave_devices(),
            Page::DataStorage => self.leave_data_storage(),
            Page::AgentAccess => self.leave_agent_page(),
            // The test lives with its section, as in tdesktop. So does an
            // armed "Press a key": left armed, it ate the next key typed
            // anywhere and bound push-to-talk to it.
            Page::Appearance => self.leave_wallpaper_gallery(),
            Page::System => self.preferences.link_handler_recheck = Default::default(),
            Page::Calls => {
                self.call_boxes.mic_test = Default::default();
                self.preferences.keybinding.end_ptt_capture();
            }
            _ => {}
        }
    }

    pub(super) fn show_settings_sub(&mut self, sub: SubPage, cx: &mut Context<Self>) {
        self.settings.nav = self.settings.nav.on_sub(sub);
        self.preferences.advanced.forget_import_offer();
        self.settings.sub_scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    /// The page the window shows: the chosen one, Account by default.
    /// Agent access turned off under its page leaves Advanced, where its
    /// switch now is.
    fn settings_page_shown(&self) -> Page {
        match self.settings.page().unwrap_or(Page::Account) {
            page if page.shown(quill::agent::access::enabled()) => page,
            _ => Page::Advanced,
        }
    }

    /// The whole settings window, in place of the chat list and the chat.
    pub(in crate::ui) fn settings_window(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let narrow = f32::from(window.viewport_size().width) < NARROW;
        // The layout follows the window's width here too (the chat columns
        // note it otherwise), so Floating's cards frame Settings.
        self.note_window_width(window, cx);
        self.settle_arrival(window, cx);
        self.settings_search_input(window, cx);
        if !window.has_active_dialog(cx) && window.focused(cx).is_none() {
            window.focus(&self.settings.focus, cx);
        }
        if self.settings.page() == Some(Page::Language) {
            self.ensure_language_box(window, cx);
        }
        if self.settings.page() == Some(Page::AgentAccess) && quill::agent::access::enabled() {
            self.ensure_agent_page(window, cx);
        }
        let searching = self.settings_searching(window, cx);
        // A narrow window shows the results in the list's place.
        let list = !narrow || (self.settings.page().is_none() && !searching);
        let page = (!narrow || self.settings.page().is_some()).then(|| self.settings_page_shown());
        if let Some(page) = page.filter(|_| !searching && self.settings.sub().is_none()) {
            self.restore_view_scroll(page);
        }
        div()
            .id("settings-window")
            .debug_selector(|| "settings-window".into())
            .track_focus(&self.settings.focus)
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .map(|this| crate::ui::chrome::frames::settings_frame(this, &self.chrome(), cx.theme()))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.settings_search_key(event, window, cx) {
                    cx.stop_propagation();
                }
            }))
            // Escape and Find are app-wide bindings: answered here first,
            // so they act on Settings rather than on the chats behind it.
            .on_action(cx.listener(|this, _: &CancelSearch, window, cx| {
                if this.preferences.keybinding.waiting().is_some() {
                    return;
                }
                // An open menu or list on the page closes first.
                if crate::ui::esc_stack::escape_belongs_to_popover(window) {
                    cx.propagate();
                    return;
                }
                if this.search_field_focused(window, cx) {
                    this.clear_settings_search(window, cx);
                } else {
                    this.settings_escape(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenChatSearch, window, cx| {
                this.focus_settings_search(None, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenSearch, window, cx| {
                this.focus_settings_search(None, window, cx);
            }))
            .when(list, |this| {
                this.child(
                    div()
                        .debug_selector(|| "settings-sidebar".into())
                        .h_full()
                        .when(narrow, |this| this.flex_1())
                        .map(|this| {
                            crate::ui::chrome::frames::card(
                                this,
                                &self.chrome(),
                                cx.theme(),
                                self.card_glass(cx).as_ref(),
                            )
                        })
                        .child(self.settings_sidebar(narrow, searching, cx)),
                )
            })
            .when(searching, |this| {
                this.child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .when(narrow, |this| {
                            this.child(div().px_4().pt_4().children(self.settings_search_field(cx)))
                        })
                        .child(self.settings_search_view(cx)),
                )
            })
            .when(!searching, |this| {
                this.when_some(page, |this, page| {
                    this.child(self.settings_page_view(page, narrow, cx))
                })
            })
            .into_any_element()
    }

    /// The right side: a page title and the page in a readable column.
    fn settings_page_view(&mut self, page: Page, narrow: bool, cx: &mut Context<Self>) -> Div {
        let sub = self.settings.sub();
        let back = self.settings_back_shown(narrow);
        let title = match sub {
            Some(sub) => pages::sub_title(sub),
            None => quill::lang::tr(page.title()),
        };
        let body = match sub {
            Some(sub) => self.settings_sub_body(sub, cx),
            None => self.settings_page_body(page, cx),
        };
        let chrome = self.chrome();
        let glass = self.card_glass(cx);
        let frame = div().flex_1().min_w_0().h_full();
        let area = div()
            .id(SharedString::from(format!("settings-page-{}", page.id())))
            .debug_selector(move || format!("settings-page-{}", page.id()))
            .size_full()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_6()
                    .w_full()
                    .max_w(px(PAGE_WIDTH))
                    .mx_auto()
                    .px_6()
                    .py_6()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .when(back, |this| {
                                this.child(
                                    Button::new("settings-page-back")
                                        .icon(IconName::ArrowLeft)
                                        .ghost()
                                        .accessibility_label(quill::lang::tr(
                                            quill::lang::keys::Q_CHAT_BACK,
                                        ))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.settings_back(narrow, cx);
                                        })),
                                )
                            })
                            .child(div().text_xl().font_semibold().child(title)),
                    )
                    .child(body),
            );
        let scroll = self.settings_scroll(page);
        crate::ui::chrome::frames::page_card(frame, &chrome, cx.theme(), glass.as_ref())
            .child(area.scrollbar_for(scroll))
    }
}

crate::ui::screenshot_demo::register_demos![
    crate::ui::screenshot_demo::DemoSpec::chat_list("ready-settings")
        .setup(|app, _, cx| app.demo_settings(Page::Account, cx)),
    crate::ui::screenshot_demo::DemoSpec::chat_list("ready-settings-privacy")
        .setup(|app, _, cx| app.demo_settings(Page::Privacy, cx)),
    crate::ui::screenshot_demo::DemoSpec::chat_list("ready-settings-privacy-blocked").setup(
        |app, _, cx| {
            app.demo_blocked_users();
            app.demo_settings(Page::Privacy, cx)
        }
    ),
    crate::ui::screenshot_demo::DemoSpec::chat_list("ready-settings-chats")
        .setup(|app, _, cx| app.demo_settings(Page::Chats, cx)),
    crate::ui::screenshot_demo::DemoSpec::chat_list("ready-settings-telegram")
        .setup(|app, _, cx| app.demo_settings(Page::Telegram, cx)),
    crate::ui::screenshot_demo::DemoSpec::chat_list("ready-settings-notifications")
        .setup(|app, _, cx| app.demo_settings(Page::Notifications, cx)),
    crate::ui::screenshot_demo::DemoSpec::chat_list("ready-settings-folders").setup(
        |app, _, cx| {
            if let Some(session) = app.demo_session.as_mut() {
                for (id, name, icon) in [
                    (1, "Work", "Work"),
                    (2, "Family", "Love"),
                    (3, "News", "Channels"),
                ] {
                    session.chat_list.chat_folders.push(
                        quill::telegram::envelope::ChatFolderInfo {
                            id,
                            name: name.into(),
                            icon_name: icon.into(),
                            color_id: -1,
                            is_shareable: false,
                            has_my_invite_links: false,
                        },
                    );
                }
            }
            app.demo_settings(Page::Folders, cx)
        }
    ),
    crate::ui::screenshot_demo::DemoSpec::chat_list("ready-settings-appearance")
        .setup(|app, _, cx| app.demo_settings(Page::Appearance, cx)),
    // Styles from files, landed on Layout (`appearance/style_rows.rs`).
    crate::ui::screenshot_demo::DemoSpec::chat_list("ready-settings-styles").setup(|app, _, cx| {
        crate::ui::appearance::demo_styles(app, cx);
        app.demo_settings(Page::Appearance, cx);
        app.settings.arrival = Some(Arrival::new(
            "appearance.layout",
            cx.background_executor().now(),
        ));
    }),
    // App icon with a custom picture chosen, landed on its row.
    crate::ui::screenshot_demo::DemoSpec::chat_list("ready-settings-app-icon-custom").setup(
        |app, _, cx| {
            crate::ui::appearance::demo_custom_icon(app, cx);
            app.demo_settings(Page::Appearance, cx);
            app.settings.arrival = Some(Arrival::new(
                "appearance.app_icon",
                cx.background_executor().now(),
            ));
        }
    ),
    // App icon with Sunset chosen, landed on its row.
    crate::ui::screenshot_demo::DemoSpec::chat_list("ready-settings-app-icon").setup(
        |app, _, cx| {
            app.set_appearance(cx, |a| a.app_icon = quill::app_icon::AppIcon::Sunset);
            app.demo_settings(Page::Appearance, cx);
            app.settings.arrival = Some(Arrival::new(
                "appearance.app_icon",
                cx.background_executor().now(),
            ));
        }
    ),
    // Glass effects on, landed on its tuning panel. QUILL_DEMO_GLASS_DIALS
    // ("bend=120,frost=20", stored steps) moves dials off the shipped look.
    crate::ui::screenshot_demo::DemoSpec::chat_list("ready-settings-glass-tuning").setup(
        |app, _, cx| {
            let tuning = crate::ui::glass::tuner::demo_dials(
                std::env::var("QUILL_DEMO_GLASS_DIALS")
                    .as_deref()
                    .unwrap_or(""),
            );
            app.set_appearance(cx, |a| {
                a.material = quill::glass::Material::Glass;
                a.glass_tuning = tuning;
            });
            app.demo_settings(Page::Appearance, cx);
            app.settings.arrival = Some(Arrival::new(
                "appearance.glass_effects",
                cx.background_executor().now(),
            ));
        }
    ),
    crate::ui::screenshot_demo::DemoSpec::chat_list("ready-settings-system")
        .setup(|app, _, cx| app.demo_settings(Page::System, cx)),
    crate::ui::screenshot_demo::DemoSpec::chat_list("ready-settings-power")
        .setup(|app, _, cx| app.demo_settings(Page::Power, cx)),
    crate::ui::screenshot_demo::DemoSpec::chat_list("ready-settings-shortcuts")
        .setup(|app, _, cx| app.demo_settings(Page::Shortcuts, cx)),
    crate::ui::screenshot_demo::DemoSpec::chat_list("ready-settings-about")
        .setup(|app, _, cx| app.demo_settings(Page::About, cx)),
    crate::ui::screenshot_demo::DemoSpec::chat_list("ready-settings-log-out").setup(
        |app, _, cx| {
            app.demo_settings(Page::Account, cx);
            // box-host: demo
            app.settings
                .set_box(crate::ui::settings_state::SettingsBox::LogOut, true);
        }
    ),
    crate::ui::screenshot_demo::DemoSpec::chat_list("ready-settings-search").setup(
        |app, window, cx| {
            app.demo_settings(Page::Account, cx);
            app.focus_settings_search(Some("notif"), window, cx);
        }
    ),
];

impl QuillApp {
    /// Screenshot demo: a long blocked-users list with the next page on its
    /// way (`ui/scroll_load.rs`).
    fn demo_blocked_users(&mut self) {
        let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> =
            self.demo_ui.sink.clone();
        let Some(session) = self.demo_session.as_mut() else {
            return;
        };
        let seq = std::sync::atomic::AtomicU64::new(session.last_seq);
        let names = [
            "Maya", "Leo", "Noa", "Omar", "Ines", "Kai", "Ruth", "Sam", "Tara", "Ugo",
        ];
        let mut ids = Vec::new();
        for (ix, name) in names.iter().enumerate() {
            let id = 9000 + ix as i64;
            let json = format!(
                r#"{{"@type":"updateUser","user":{{"id":{id},"first_name":"{name}","last_name":"Blocked","type":{{"@type":"userTypeRegular"}}}}}}"#
            );
            if let Some(owned) = quill::telegram::client::copy_and_parse(&json, &seq, &sink) {
                session.apply(owned);
            }
            ids.push(id);
        }
        session.settings.blocked_total = 120;
        session.settings.blocked_senders = Fetch::Loading {
            stale: Some(ids),
            request: quill::ids::RequestId(1),
        };
        self.demo_ui.seq.store(
            seq.load(std::sync::atomic::Ordering::SeqCst),
            std::sync::atomic::Ordering::SeqCst,
        );
    }

    /// Screenshot demos: Settings on `page`, signed in as the demo profile.
    fn demo_settings(&mut self, page: Page, cx: &mut Context<Self>) {
        if let Some(session) = self.demo_session.as_mut() {
            self.demo_ui
                .seq
                .store(session.last_seq, std::sync::atomic::Ordering::SeqCst);
            super::profile::apply_ready_profile_edit(
                session,
                &self.demo_ui.sink,
                &self.demo_ui.seq,
            );
        }
        self.open_settings(Some(page), cx);
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod tests;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod close_tests;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod newsfeed_link_tests;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "scrollbar_tests.rs"]
mod scrollbar_tests;
