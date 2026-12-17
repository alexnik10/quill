//! Navigation keeps chat rows in the sidebar and preferences in Settings.
#![deny(clippy::indexing_slicing)]
use super::app::QuillApp;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::agent::ui_driver::guard::{self, HardSurface};
use quill::new_chat::NewChatKind;
use quill::settings_catalog::Page;
use quill::telegram::envelope::ChatKind;

#[derive(Clone, Copy, Debug)]
pub(super) enum NavigationAction {
    /// `parity:platform-new-window`: the open chat in a window of its own.
    NewWindow,
    Saved,
    MyProfile,
    MyStories,
    EmojiStatus,
    MyGroups,
    MyChannels,
    Contacts,
    NightMode,
    Downloads,
    Group,
    Channel,
    Communities,
    ArchivedStickers,
    Storage,
    Business,
    Subscriptions,
    Stars,
    Premium,
    MyGifts,
    ChatGifts,
    /// The send-gift dialog for the open chat's user or channel.
    SendGift,
    ChatMute,
    ChatArchive,
    ChatFolders,
    SharedMedia,
    ExportChat,
    ViewAsTopics,
    NewTopic,
    Appearance,
    Privacy,
    TwoFa,
    Sessions,
    Websites,
    Passcode,
    Account,
    Accounts,
    Notifications,
    Profile,
    ContactsSettings,
    CallSettings,
    /// Settings → Language (`parity:appearance-localization`).
    Language,
    MarkRead,
    Settings,
    Archive,
    ArchiveToList,
}
impl NavigationAction {
    /// Settings boxes open over the settings window; everything else
    /// (a chat, a panel, a tab) needs the chats back on screen.
    fn stays_in_settings(self) -> bool {
        matches!(
            self,
            Self::ArchivedStickers
                | Self::Storage
                | Self::Business
                | Self::Subscriptions
                | Self::Stars
                | Self::Premium
                | Self::MyGifts
                | Self::NightMode
                | Self::Appearance
                | Self::Privacy
                | Self::TwoFa
                | Self::Sessions
                | Self::Websites
                | Self::Passcode
                | Self::Account
                | Self::Accounts
                | Self::Notifications
                | Self::Profile
                | Self::ContactsSettings
                | Self::CallSettings
                | Self::Language
                | Self::Settings
                | Self::ArchiveToList
        )
    }

    /// The surface agents never use that the action opens: every settings
    /// box, and the payment ones a chat opens.
    fn hard_surface(self) -> Option<HardSurface> {
        match self {
            Self::Stars | Self::Premium | Self::Subscriptions | Self::MyGifts | Self::SendGift => {
                Some(HardSurface::Payments)
            }
            Self::Passcode => Some(HardSurface::Passcode),
            Self::TwoFa | Self::Websites => Some(HardSurface::Security),
            Self::Account | Self::Accounts => Some(HardSurface::Account),
            // Toggles that write a setting without opening Settings.
            Self::NightMode | Self::ArchiveToList => Some(HardSurface::Setting),
            other => other.stays_in_settings().then_some(HardSurface::Settings),
        }
    }
}

impl QuillApp {
    pub(super) fn navigate(
        &mut self,
        action: NavigationAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if action
            .hard_surface()
            .is_some_and(guard::refuse_hard_if_injecting)
        {
            return;
        }
        // Only the main window draws Settings: an action from a chat
        // window's menu acts there and leaves the main window's page open.
        if !action.stays_in_settings() && !self.windows.in_window() {
            self.close_settings();
        }
        match action {
            NavigationAction::ChatMute => {
                if let Some(chat) = self.session().and_then(|s| s.open_chat_id())
                    && self
                        .session()
                        .is_some_and(|s| s.chats.get(&chat.0).is_some_and(|c| s.effective_muted(c)))
                {
                    self.apply_chat_mute(chat, 0, cx);
                } else {
                    self.open_mute_menu(cx);
                }
            }
            NavigationAction::ChatArchive => {
                if let Some(chat) = self.session().and_then(|s| s.open_chat_id()) {
                    self.toggle_archive(chat, cx);
                }
            }
            NavigationAction::NewWindow => {
                if let Some(chat) = self.session().and_then(|s| s.open_chat_id()) {
                    self.open_chat_in_new_window(chat, window, cx);
                }
            }
            NavigationAction::ChatFolders => {
                if let Some(chat) = self.session().and_then(|s| s.open_chat_id()) {
                    self.open_folder_menu(chat, cx);
                }
            }
            NavigationAction::SharedMedia => self.open_shared_media_ui(cx),
            NavigationAction::ViewAsTopics => {
                if let Some((chat_id, topics)) = self.session().and_then(|s| {
                    let id = s.open_chat_id()?;
                    Some((id, s.chat_views_as_topics(id)))
                }) {
                    self.set_chat_view_as_topics_ui(chat_id, !topics, cx);
                }
            }
            NavigationAction::NewTopic => {
                if let Some(chat) = self.session().and_then(|s| s.open_chat_id()) {
                    self.open_forum_topic_editor(chat, None, window, cx);
                }
            }
            NavigationAction::ExportChat => {
                if let Some(chat) = self.session().and_then(|s| s.open_chat_id()) {
                    self.start_chat_export(chat, cx);
                }
            }
            NavigationAction::Saved => {
                self.open_saved_messages(window, cx);
            }
            NavigationAction::MyProfile => {
                if let Some(me) = self.session().and_then(|s| s.my_user_id) {
                    self.open_user_panel(me, window, cx);
                }
            }
            NavigationAction::MyStories => self.open_my_stories(window, cx),
            NavigationAction::EmojiStatus => self.open_emoji_status_picker(window, cx),
            NavigationAction::MyGroups => self.open_my_chats(false, cx),
            NavigationAction::MyChannels => self.open_my_chats(true, cx),
            NavigationAction::Contacts => self.open_contacts_tab(cx),
            NavigationAction::NightMode => {
                let dark = self.night_mode_on();
                let (theme, auto_night) = quill::main_menu::night_mode_toggle(dark);
                self.set_appearance(cx, |a| {
                    a.theme = theme;
                    a.auto_night = auto_night;
                });
            }
            NavigationAction::Downloads => {
                self.toggle_downloads_panel();
                cx.notify();
            }
            NavigationAction::Group => {
                self.open_new_chat(NewChatKind::Group, window, cx);
            }
            NavigationAction::Channel => {
                self.open_new_chat(NewChatKind::Channel, window, cx);
            }
            NavigationAction::Communities => {
                self.open_community_hub(cx);
            }
            NavigationAction::ArchivedStickers => {
                self.open_archived_stickers(cx);
            }
            NavigationAction::Storage => {
                self.open_data_storage(cx);
            }
            NavigationAction::Business => self.open_business(window, cx),
            NavigationAction::Subscriptions => {
                self.open_subscriptions(cx);
            }
            NavigationAction::Stars => self.open_stars(cx),
            NavigationAction::Premium => self.open_premium(cx),
            NavigationAction::MyGifts => self.open_my_gifts(cx),
            NavigationAction::ChatGifts => {
                let owner = self.session().and_then(|s| {
                    let chat = s.chats.get(&s.open_chat_id()?.0)?;
                    match chat.kind {
                        ChatKind::Private { user_id } if user_id.0 > 0 => {
                            Some(quill::telegram::envelope::MessageSender::User {
                                user_id: user_id.0,
                            })
                        }
                        ChatKind::Supergroup {
                            is_channel: true, ..
                        } => Some(quill::telegram::envelope::MessageSender::Chat {
                            chat_id: chat.id.0,
                        }),
                        _ => None,
                    }
                });
                if let Some(owner) = owner {
                    self.open_gifts(owner, cx);
                }
            }
            NavigationAction::SendGift => self.open_send_gift_dialog(window, cx),
            NavigationAction::Appearance => {
                self.open_settings_on(Page::Appearance, cx);
                cx.notify();
            }
            NavigationAction::Privacy => {
                self.open_settings(Some(Page::Privacy), cx);
                cx.notify();
            }
            NavigationAction::TwoFa => {
                self.open_twofa(cx);
            }
            NavigationAction::Sessions => {
                self.open_sessions(cx);
            }
            NavigationAction::Passcode => self.open_passcode(cx),
            NavigationAction::Websites => {
                self.open_websites(cx);
            }
            NavigationAction::Account => {
                self.open_account_lifecycle(cx);
            }
            NavigationAction::Accounts => {
                self.open_accounts(cx);
            }
            NavigationAction::Settings => self.open_settings(None, cx),
            NavigationAction::Notifications => self.open_notification_settings(cx),
            NavigationAction::Profile => self.open_edit_profile_dialog(window, cx),
            NavigationAction::ContactsSettings => self.open_settings(Some(Page::Account), cx),
            NavigationAction::CallSettings => self.open_settings(Some(Page::Calls), cx),
            NavigationAction::Language => self.open_language_box(window, cx),
            NavigationAction::MarkRead => self.mark_all_chats_as_read(false, cx),
            NavigationAction::Archive => self.open_archive_folder(cx),
            NavigationAction::ArchiveToList => self.toggle_archive_in_main_menu(cx),
        }
        cx.notify();
    }
    /// Whether a dark theme is in effect (the Night Mode switch).
    pub(super) fn night_mode_on(&self) -> bool {
        quill::main_menu::night_mode_on(
            self.preferences
                .appearance_applied
                .as_ref()
                .map(|(mode, ..)| *mode == gpui_kit::component::theme::ThemeMode::Dark),
            self.appearance.theme,
        )
    }
}

/// Drag payload for the chat list's resize edge.
#[derive(Clone, Copy)]
pub(super) struct SidebarResize;

impl Render for SidebarResize {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // The drag has no preview; the column itself follows the pointer.
        div()
    }
}

impl QuillApp {
    /// The chat list's right edge: drag to resize, double-click to reset.
    pub(super) fn sidebar_resize_handle(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("sidebar-resize-handle")
            .relative()
            .w_0()
            .h_full()
            .flex_none()
            .child(
                div()
                    .id("sidebar-resize-hit")
                    .debug_selector(|| "sidebar-resize-hit".into())
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(-3.))
                    .w(px(6.))
                    .cursor_col_resize()
                    .map(|this| {
                        crate::ui::chrome::frames::resize_handle(this, &self.chrome(), cx.theme())
                    })
                    .on_drag(SidebarResize, |_, _, _, cx| cx.new(|_| SidebarResize))
                    .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                        if event.click_count() == 2 {
                            this.set_sidebar_width(
                                px(quill::settings::DEFAULT_SIDEBAR_WIDTH),
                                window,
                                cx,
                            );
                        }
                    })),
            )
    }

    pub(super) fn set_sidebar_width(
        &mut self,
        width: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The conversation keeps its minimum beside the list.
        let max = self
            .max_list_width()
            .min(px(quill::settings::MAX_SIDEBAR_WIDTH));
        let width = width.min(max).max(px(quill::settings::MIN_SIDEBAR_WIDTH));
        if width != self.frame.sidebar_width {
            self.frame.sidebar_width = width;
            self.schedule_window_state_save(window, cx);
            cx.notify();
        }
    }

    /// Save the window geometry shortly after the last change (moves and
    /// resizes arrive as a stream). The newest state is staged at once; the
    /// write itself runs on a background thread, and quitting flushes it
    /// ([`flush_settings_on_quit`]).
    pub(super) fn schedule_window_state_save(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stage_window_state(window);
        if matches!(
            self.frame.window_state_save,
            super::frame_state::StateSaveTimer::Scheduled { .. }
        ) {
            return;
        }
        let timer = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(600))
                .await;
            let _ = this.update_in(cx, |this, window, _| {
                this.stage_window_state(window);
                quill::settings::save_staged_window_state();
            });
            // Idle whether or not the window was still there, so the next
            // move can schedule again.
            let _ = this.update(cx, |this, _| {
                this.frame.window_state_save = super::frame_state::StateSaveTimer::Idle;
            });
        });
        self.frame.window_state_save =
            super::frame_state::StateSaveTimer::Scheduled { _timer: timer };
    }

    fn stage_window_state(&self, window: &Window) {
        // Demo windows run on an isolated app root; nothing to protect.
        if let Some(state) = self.window_state(window).sanitized() {
            quill::settings::stage_window_state(state);
        }
    }

    /// What `window_state.json` gets for this window now.
    pub(super) fn window_state(&self, window: &Window) -> quill::settings::WindowState {
        let (bounds, maximized) = match window.window_bounds() {
            WindowBounds::Windowed(bounds) => (bounds, false),
            WindowBounds::Maximized(bounds) => (bounds, true),
            // Fullscreen is not restored; keep the windowed geometry.
            WindowBounds::Fullscreen(bounds) => (bounds, false),
        };
        quill::settings::WindowState {
            x: f32::from(bounds.origin.x),
            y: f32::from(bounds.origin.y),
            width: f32::from(bounds.size.width),
            height: f32::from(bounds.size.height),
            maximized,
            sidebar_width: f32::from(self.frame.sidebar_width),
            sidebar_hidden: self.frame.sidebar.hidden(),
        }
    }
}

/// Quitting writes the staged window state and every setting still queued
/// for the settings writer. Called once at startup, before any setting can
/// be saved.
pub(crate) fn flush_settings_on_quit(cx: &mut App) {
    after_windows_on_quit(cx, || {
        quill::settings::flush_window_state();
        quill::settings::flush_deferred_writes();
    });
}

/// Runs `work` at quit once GPUI has dropped every window, so a write
/// that stalls on a hung disk leaves no frozen window on screen.
fn after_windows_on_quit(cx: &mut App, work: impl FnOnce() + 'static) {
    let mut work = Some(work);
    cx.on_app_quit(move |_| {
        let work = work.take();
        async move { work.into_iter().for_each(|work| work()) }
    })
    .detach();
}

#[cfg(test)]
#[path = "navigation_quit_tests.rs"]
mod quit_tests;
