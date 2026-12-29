//! impl Render for QuillApp (root view composition).
#![deny(clippy::indexing_slicing)]

use super::actions::{
    CancelSearch, CloseWindow, FirstChat, FocusSidebar, LastChat, LockApp, MarkChatRead,
    MinimizeWindow, NextChat, NextFolder, OpenArchive, OpenContacts, OpenHelp, OpenPinnedChat,
    OpenSavedMessages, OpenSearch, OpenSettings, OpenShortcuts, PrevChat, PrevFolder, QuitApp,
    ShowAccount, ShowChatMenu, ShowChatPreview, StoryTogglePause, SubmitCode, SubmitPassword,
    SubmitPhone, ToggleFullscreen, ToggleSidebar, ToggleTheme, ZoomWindow,
};
use super::app::QuillApp;
use super::command_shortcuts::CommandActions;
#[cfg(not(target_arch = "wasm32"))]
use super::main_title_bar::{main_title_bar, menu_bar_peek_strip};
use super::window_actions::WindowActions;
use crate::ui::dismiss_layer::DismissLayer;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::agent::ui_driver::guard::{self, HardSurface};
use quill::auth::{AuthAction, view_for};
use quill::ids::ChatId;
use quill::state::connection_indicator;
impl QuillApp {
    fn update_banner_slot(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = matches!(
            self.preferences.update_state,
            quill::updater::UpdateState::Installed(_, quill::updater::ChangelogBanner::Shown)
        );
        let now = super::surface_reveal::now_in(cx);
        let animate = super::surface_reveal::animate(cx);
        let (drawn, moving) = {
            let Ok(mut presence) = self.frame.surfaces.update_banner.try_borrow_mut() else {
                return None;
            };
            let drawn = presence.follow(open.then_some(()), 0, animate, now);
            (drawn, presence.moving(now))
        };
        if moving {
            self.request_animation_tick(60, cx);
        }
        let drawn = drawn?;
        Some(super::surface_reveal::slide_open(
            self.update_banner(cx),
            drawn.shown,
            self.frame.surfaces.update_banner_size.height.clone(),
            px(36.),
            px(0.),
            super::surface_reveal::Attached::Top,
        ))
    }

    /// What each frame of the main window starts with, whether it renders
    /// the app or only redraws the animation layers. The first call of a
    /// frame counts: `QuillApp` renders ahead of the layers.
    pub(super) fn main_frame_starts(
        &mut self,
        window: &mut Window,
        draw: super::image_budget::WindowDraw,
        cx: &mut Context<Self>,
    ) {
        let frame = window.frame_number();
        if self.frame.frame_started.replace(frame) == frame {
            return;
        }
        self.sticker_frame_starts(cx);
        // Bounded image memory: retired images no window can show any
        // more leave the atlas, then this frame counts (`image_budget`).
        super::image_budget::begin_main_frame(window, draw, cx);
        self.note_frame_timing(window, cx);
        let display = self.frame.clock_timing.get().map(|timing| timing.display);
        super::sticker_player::note_display(None, display, window, cx);
        super::glyph_sweep::start_frame(window, cx);
        if let Some(cache) = self.slices.image_cache() {
            cache.update(cx, |cache, cx| cache.trim(window, cx));
        }
        self.schedule_idle_image_trim(cx);
    }
}

impl Render for QuillApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The main window draws with its own view state in place; what was
        // there (a chat window's, when this draw interrupts its input) is
        // restored once the root is built, and around its layout and paint
        // (`WindowScope`).
        quill::startup_trace::mark("first_render");
        super::frame_clock::trace_slice_render("app");
        let outer_scope = self.windows.scope;
        self.set_window_scope(None);
        self.main_window.handle = Some(window.window_handle());
        self.release_viewer_key_probe(window, cx);
        self.sync_update_pill();
        self.main_frame_starts(window, super::image_budget::WindowDraw::Whole, cx);
        self.sync_emoji_style(cx);
        let image_cache = self.slices.image_cache();
        self.sync_capture_block(window);
        self.sync_viewer_hdr(window);
        self.sync_window_title(window);
        // Locked, a preview left open fetches nothing: its files wait for
        // the unlock (what runs while locked is ingest and teardown).
        if !self.lock_waits() {
            self.sync_premium_preview_files();
        }
        super::window_frame::sync(window, cx, self.appearance.native_window_frame);
        // Rows the history list painted last frame are what the user saw.
        self.passcode_frame(window, cx);
        self.report_visible_history(
            window.is_window_active() && !self.account.passcode.is_locked(),
            cx,
        );
        self.report_visible_sponsored(
            window.is_window_active() && !self.account.passcode.is_locked(),
        );
        // A main window that drew no history (no chat open, a gated pane)
        // shows none of its message widgets; profile widgets have their own pass.
        if !self.slices.window.conversation_shown() {
            self.widgets_left_history(None);
        }
        self.begin_profile_widget_pass(cx);
        let history_drawn = self.slices.window.history_drawn();
        self.players.inline_videos.set_scale(window.scale_factor());
        self.widgets.scales.insert(None, window.scale_factor());
        // First: what follows asks whether the viewer still covers.
        self.follow_viewer_cover(cx);
        self.widgets_frame_start(None, cx);
        // Picture-in-Picture outlives neither its message, the account
        // nor an unlocked app.
        self.check_video_pip(cx);
        self.inline_videos_frame_start(history_drawn, window, cx);
        // Animations run while any Quill window is in front, a chat
        // window's included; the main window's own hold still while the
        // active chat window hides it whole (`chat_window::cover`).
        let main_active = window.is_window_active() || super::frame_clock::assume_active();
        self.note_main_place(window, main_active);
        self.frame.main_active.set(main_active);
        let was_active = self.frame.window_active.get();
        let active = self.follow_windows(cx);
        if active && !was_active {
            self.resume_global_ptt_permission(cx);
            self.resume_qr_clock(cx);
        }
        self.sync_video_avatar(active, window.scale_factor(), cx);
        self.sync_userpic_videos(active, window.scale_factor(), history_drawn);
        self.viewer_follow_window_fullscreen(window);
        self.frame.media_roots_frame.set(None);
        // Spoiler specks painted last frame keep drifting.
        if super::spoiler_fx::take_text_painted(window) && self.specks_in_sight(cx)
            || super::spoiler_fx::revealing()
        {
            self.request_animation_tick(30, cx);
        }
        let status_toast = self.status_toast_in(None, cx);
        let story_editor = self.story_editor_layer(window, cx);
        // The menus' and layers' focus hand-off runs first in
        // `per_window_upkeep`, so a chat window's frame runs its own.
        // The rest is the app's: no window asked for what it opens.
        self.unasked(|this| this.frame_upkeep(window, cx));
        // Locked: the lock screen is all this window builds.
        if self.account.passcode.is_locked() {
            return self.locked_root(outer_scope, cx);
        }
        let auth_state = self.current_auth();
        let auth = view_for(&auth_state);
        let inputs_live =
            (self.live.is_some() || self.auth_demo.demo_inputs) && !self.shows_disk_screen();
        let show_phone = inputs_live && matches!(auth.action, AuthAction::EnterPhone);
        let show_code = inputs_live && matches!(auth.action, AuthAction::EnterCode);
        let show_password = inputs_live && matches!(auth.action, AuthAction::EnterPassword);
        let show_qr = inputs_live && matches!(auth.action, AuthAction::WaitOtherDevice);
        // Slice parity:platform-offline-indicator — re-read every frame
        // (the 40ms `poll_live` loop applies `updateConnectionState` and
        // re-renders), so the indicator follows TDLib live.
        let connection = self
            .session()
            .map(|session| session.connection)
            .and_then(connection_indicator);
        // Before the page is built: the chat header reads it too.
        let connection_lost = self.follow_outage(connection.is_some(), cx);
        // A focus left on something no longer drawn comes back where the
        // root's actions reach it: Settings while open, else the chat's
        // composer, else the chat list.
        self.frame.keyboard.watch(window, cx, |app, cx| {
            let settings = app.settings.open().then(|| app.settings.focus.clone());
            settings
                .into_iter()
                .chain([
                    app.composer.read(cx).focus_handle(cx),
                    app.message_ui.history_focus.clone(),
                    app.chat_list.focus_chat_list.clone(),
                    app.focus_sidebar.clone(),
                ])
                .collect()
        });
        // Everything up to the viewer's layer is behind it.
        self.frame
            .building
            .set(super::media_viewer::Stacking::Behind);
        let root = div()
            .flex()
            .flex_col()
            .size_full()
            .relative()
            .bg(cx.theme().background)
            // Floating: the wallpaper under the strip and the cards.
            .children(self.window_backdrop_layer(cx))
            // Window-wide text selection: message text can be selected and
            // copied within a message (Telegram Desktop).
            .child(gpui_kit::base::TextSelectionLayer)
            // Input in the main window puts its own state in place.
            .child(super::chat_window::scope_probe(cx.weak_entity(), None))
            .child(self.frame.keyboard.anchor())
            // Batch 4: input clock for the online/idle presence.
            .child(super::presence::input_probe())
            // The viewer's Space hold ends on the key-up (key-downs reach it
            // through the keystroke interceptor).
            .capture_key_up(cx.listener(|this, event: &KeyUpEvent, _, cx| {
                if this.viewer_key_up(&event.keystroke.key, cx) {
                    cx.stop_propagation();
                }
            }))
            // The composer, history, selection, in-chat search and viewer
            // actions, the same list every chat window binds.
            .window_actions(cx.weak_entity(), None)
            .on_action(cx.listener(|this, _: &LockApp, _, cx| {
                this.dismiss_menu_bar_if_active(cx);
                this.lock_by_passcode(cx);
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
                this.dismiss_menu_bar_if_active(cx);
                this.navigate(super::navigation::NavigationAction::Settings, window, cx);
            }))
            .on_action(cx.listener(|this, _: &QuitApp, window, cx| {
                if guard::refuse_hard_if_injecting(HardSurface::Window) {
                    return;
                }
                this.exit_after_exports(super::export_quit::quit_app, window, cx);
            }))
            // kit Phase 7: window-chrome actions behind the File / Window /
            // View / Help menus (same dispatch path as the key bindings).
            .on_action(cx.listener(|this, _: &CloseWindow, window, cx| {
                if guard::refuse_hard_if_injecting(HardSurface::Window) {
                    return;
                }
                this.dismiss_menu_bar_if_active(cx);
                if this.close_main_window(window, cx) {
                    window.remove_window();
                }
            }))
            .on_action(cx.listener(|this, _: &MinimizeWindow, window, cx| {
                if guard::refuse_hard_if_injecting(HardSurface::Window) {
                    return;
                }
                this.dismiss_menu_bar_if_active(cx);
                if quill::tray::minimize_hides_main_window(
                    this.run_in_background(),
                    quill::tray::tray_available(),
                    cfg!(target_os = "macos"),
                ) {
                    crate::ui::link_inbox::hide_main_window(window, cx);
                } else {
                    window.minimize_window();
                }
            }))
            .on_action(cx.listener(|this, _: &ZoomWindow, window, cx| {
                if guard::refuse_hard_if_injecting(HardSurface::Window) {
                    return;
                }
                this.dismiss_menu_bar_if_active(cx);
                window.zoom_window();
            }))
            .on_action(cx.listener(|this, _: &ToggleFullscreen, window, cx| {
                if guard::refuse_hard_if_injecting(HardSurface::Window) {
                    return;
                }
                this.dismiss_menu_bar_if_active(cx);
                window.toggle_fullscreen();
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, window, cx| {
                this.dismiss_menu_bar_if_active(cx);
                this.toggle_sidebar(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleTheme, _, cx| {
                this.dismiss_menu_bar_if_active(cx);
                this.cycle_theme_by_key(cx);
            }))
            .on_action(cx.listener(|this, _: &OpenHelp, _, cx| {
                this.dismiss_menu_bar_if_active(cx);
                this.open_link("https://github.com/shinycake/quill", cx);
            }))
            .on_action(cx.listener(|this, _: &OpenShortcuts, _, cx| {
                this.dismiss_menu_bar_if_active(cx);
                this.open_settings(Some(quill::settings_catalog::Page::Shortcuts), cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NextChat, window, cx| {
                if this.menu_bar.read(cx).is_active() {
                    cx.propagate();
                    return;
                }
                this.step_open_chat(1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PrevChat, window, cx| {
                if this.menu_bar.read(cx).is_active() {
                    cx.propagate();
                    return;
                }
                this.step_open_chat(-1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusSidebar, window, cx| {
                if this.menu_bar.read(cx).is_active() {
                    cx.propagate();
                    return;
                }
                this.focus_sidebar_action(window, cx);
            }))
            // Shortcut pack (see `shortcut_pack.rs`): a handler that has no
            // use for the key propagates it to the focused input. The chat
            // list's keys are the main window's.
            .on_action(cx.listener(|this, action: &OpenPinnedChat, window, cx| {
                if !this.open_pinned_by_key(action.index, window, cx) {
                    cx.propagate();
                }
            }))
            // Not propagated even when nothing switches: the key would type.
            .on_action(cx.listener(|this, action: &ShowAccount, window, cx| {
                this.show_account_by_key(action.index, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenSavedMessages, window, cx| {
                if !this.open_saved_by_key(window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &OpenArchive, window, cx| {
                if !this.open_archive_by_key(window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &OpenContacts, window, cx| {
                if !this.open_contacts_by_key(window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &FirstChat, window, cx| {
                if !this.open_edge_chat_by_key(false, window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &LastChat, window, cx| {
                if !this.open_edge_chat_by_key(true, window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &PrevFolder, window, cx| {
                if !this.step_folder_by_key(false, window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &NextFolder, window, cx| {
                if !this.step_folder_by_key(true, window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &MarkChatRead, window, cx| {
                if !this.mark_read_by_key(window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &ShowChatMenu, window, cx| {
                if !this.chat_menu_by_key(window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &ShowChatPreview, window, cx| {
                if !this.chat_preview_by_key(window, cx) {
                    cx.propagate();
                }
            }))
            .command_actions(cx)
            .on_action(cx.listener(|this, _: &OpenSearch, window, cx| {
                this.dismiss_menu_bar_if_active(cx);
                this.open_search_ui(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CancelSearch, window, cx| {
                if this.menu_bar.read(cx).is_active()
                    || super::esc_stack::escape_belongs_to_popover(window)
                {
                    cx.propagate();
                    return;
                }
                this.cancel_search(window, cx);
            }))
            // The story viewer is the main window's. Only while it is open:
            // otherwise the key reaches the focused input.
            .on_action(cx.listener(|this, _: &StoryTogglePause, window, cx| {
                if this.menu_bar.read(cx).is_active() {
                    cx.propagate();
                    return;
                }
                if this.stories.viewer.is_open() && !this.story_text_input_open(window, cx) {
                    this.toggle_story_pause(cx);
                } else {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &SubmitPhone, window, cx| {
                this.submit_phone(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SubmitCode, window, cx| {
                this.submit_code(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SubmitPassword, window, cx| {
                this.submit_password(window, cx);
            }))
            .children(self.root_title_bar(cx))
            .children(self.frozen_banner(cx))
            .children(self.disk_low_banner(cx))
            .children(self.live_share_strip(cx))
            .children(self.unconfirmed_login_banner(cx))
            .children(self.update_banner_slot(cx))
            // The page under the bars, with the connection pill over its
            // lower left corner (`connection_pill`).
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .when(
                        self.pane_mode() == super::app::PaneMode::Connecting
                            && !self.shows_disk_screen(),
                        |this| {
                            // Sign-in replaces the chat layout until the account is
                            // ready; the first-run onboarding comes before it.
                            let page = match self.first_run_view(cx) {
                                Some(first_run) => first_run,
                                None => self.onboarding(
                                    &auth,
                                    show_phone,
                                    show_code,
                                    show_password,
                                    show_qr,
                                    cx,
                                ),
                            };
                            this.child(div().flex_1().min_h_0().child(page))
                        },
                    )
                    .when(
                        self.pane_mode() != super::app::PaneMode::Connecting,
                        |this| {
                            // The onboarding replayed from Settings takes the
                            // signed-in layout's place until it is finished.
                            match self.first_run_view(cx) {
                                Some(first_run) => {
                                    this.child(div().flex_1().min_h_0().child(first_run))
                                }
                                // Settings covers the chat list and the chat.
                                None if self.settings.open() => {
                                    this.child(self.settings_window(window, cx))
                                }
                                None if self.sim_restricted() => {
                                    this.child(self.sim_binding_page(true, cx))
                                }
                                None => this.child(self.shell_columns(
                                    &auth,
                                    show_phone,
                                    show_code,
                                    show_password,
                                    show_qr,
                                    window,
                                    cx,
                                )),
                            }
                        },
                    )
                    .children(self.connection_pill(connection, connection_lost, cx)),
            )
            // Screenshot demos keep their caption as a fixed footer line
            // (`QUILL_DEMO_HIDE_STATUS=1` hides it, for recordings). The
            // embedded WASM website demo hides it so the UI fills 100% of the
            // laptop viewport height.
            .when(self.show_demo_status_line(), |this| {
                this.child(
                    div()
                        .id("status-line")
                        .flex_none()
                        .min_h(px(24.))
                        .px_3()
                        .role(Role::Label)
                        .aria_label(self.connection.status_note().to_string())
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(self.connection.status_note().to_string()),
                )
            })
            // Layers that are pages of the window (tdesktop `LayerWidget`s
            // and the Instant View reader) sit under the media and story
            // viewers, which open from them: tdesktop's viewer is its own
            // window over everything.
            // The reaction button on the hovered message, under every layer.
            .children(self.hover_reaction_layer(cx))
            // Settings → Privacy: the per-rule editor and the always/never
            // exception list, over the settings page.
            .when_some(self.privacy_editor_overlay(cx), |this, overlay| {
                this.child(overlay)
            })
            .when_some(self.privacy_exceptions_overlay(cx), |this, overlay| {
                this.child(overlay)
            })
            // Avatar-click profile layer (tdesktop `Info::LayerWidget`).
            .when_some(self.profile_modal_overlay(window, cx), |this, overlay| {
                this.child(overlay)
            })
            // Revenue and affiliate pages (tdesktop `Info::LayerWidget`).
            .when_some(self.earn_layer(window, cx), |this, layer| this.child(layer))
            // The Instant View reader.
            .when_some(self.instant_view_overlay(cx), |this, overlay| {
                this.child(overlay)
            });
        self.frame
            .building
            .set(super::media_viewer::Stacking::Front);
        let root = root
            .when(self.viewer.state.is_open(), |this| {
                this.child(self.media_viewer_overlay(window, cx))
            })
            .children(self.first_run_window_cover(cx))
            // Live: the latest status note is a transient toast floating
            // above the composer — no layout shift, no click capture, gone
            // after a few seconds. It paints above the media viewer too
            // ("Saved to Downloads", "Frame copied"), clear of its controls.
            .when_some(status_toast, |this, note| {
                let insets = self.toast_insets(window, cx);
                this.child(self.status_toast_layer(&note, insets, cx))
            })
            .children(self.custom_emoji_card(cx))
            .children(self.photo_editor_overlay(cx))
            // The story editor, and the composer (the send box) over it
            // once the edit is rendered.
            .children(story_editor)
            // Phase 9.3: story composer overlay above the story viewer.
            .when(
                self.stories.composer.is_open() && !self.story_editor_in_front(),
                |this| this.child(self.story_composer_overlay(window, cx)),
            )
            // Phase 9.7: chat story page overlay (albums / chat page /
            // archive) above the story composer.
            .when(self.stories.page.is_some(), |this| {
                this.child(self.story_page_overlay(cx))
            })
            // Phase 9.1: story viewer overlay above the media viewer and
            // story page (clicking a story in the archive/album/chat page
            // opens the viewer over it).
            .when(self.stories.viewer.is_open(), |this| {
                match self.story_slot() {
                    Some(slot) => this.child(slot),
                    None => this.child(
                        self.story_viewer_overlay(f32::from(window.viewport_size().width), cx),
                    ),
                }
            })
            // kit Phase 2 (redo): add-contact now hosted in a kit Dialog
            // via the shell sync — render wiring deleted.
            // kit Phase 2 (redo): edit-profile now hosted in a kit Dialog
            // via the shell sync — render wiring deleted.
            // kit Phase 2 (redo): vCard import now hosted in a kit Dialog
            // via the shell sync — render wiring deleted.
            // kit Phase 2 (redo): G1 dialogs now hosted in kit Dialogs
            // via the shell sync — render wiring deleted.
            // kit Phase 2 (redo): B1 dialogs now hosted in kit Dialogs via
            // the shell sync — render wiring deleted.
            // kit Phase 2 (redo): folder dialogs now hosted in kit Dialogs
            // via the shell sync — render wiring deleted.
            // kit Phase 2 (redo): call confirm now hosted in a kit Dialog
            // via the shell sync — render wiring deleted.
            // kit Phase 2 (redo): storage usage now hosted in a kit Dialog
            // via the shell sync — render wiring deleted.
            // kit Phase 2 (redo): two-step verification now hosted in a kit
            // Dialog via the shell sync — render wiring deleted.
            // kit Phase 2 (redo): sessions now hosted in a kit Dialog via
            // the shell sync — render wiring deleted.
            // kit Phase 2 (redo): websites now hosted in a kit Dialog via
            // the shell sync — render wiring deleted.
            // kit Phase 2 (redo): archive settings now hosted in a kit
            // Dialog via the shell sync — render wiring deleted.
            // kit Phase 2 (redo): appearance now hosted in a kit Dialog via
            // the shell sync — render wiring deleted.
            // Phase C1: call overlay above everything else.
            .when_some(self.call_overlay(cx), |this, overlay| this.child(overlay))
            .children(self.reaction_flight_layer(cx))
            // Phase C3a: group-call (voice chat) overlay above the call
            // overlay.
            .when_some(self.group_call_overlay(cx), |this, overlay| {
                this.child(overlay)
            })
            // kit Phase 2 (redo): group-call start now hosted in a kit
            // Dialog via the shell sync — render wiring deleted.
            // kit Phase 2 (redo): scheduled messages now hosted in a kit
            // Dialog via the shell sync — render wiring deleted.
            // M1: right-click message context menu.
            .when_some(self.message_ui.menu.at(), |this, menu| {
                this.child(self.message_menu_overlay(menu, window.can_preview_files(), cx))
            })
            // The expanded reaction selector, where the menu was, or the
            // emoji status selector under the main menu.
            .when_some(
                self.pickers.media_panel.selector_anchor(),
                |this, position| {
                    let panel = self.media_panel(cx);
                    let panel = self.movable_selector(panel, cx);
                    let panel = self.selector_panel(panel);
                    let at = self.pickers.media_panel.selector_stands_at();
                    this.child(
                        DismissLayer::menu(
                            "reaction-selector-layer",
                            cx.listener(|this, _, _, cx| {
                                this.close_media_panel(cx);
                            }),
                        )
                        .anchored_at(position, at.unwrap_or(position), panel, self.look(), cx)
                        .decorations(self.panel_painter()),
                    )
                },
            )
            // Slice CL1: right-click chat-row context menu.
            .when_some(self.message_ui.menu.row_copy(), |this, menu| {
                this.child(self.chat_menu_overlay(menu, cx))
            })
            .when_some(
                self.chat_list.global.story_menu,
                |this, (chat_id, position)| {
                    this.child(self.story_menu_overlay(chat_id, position, cx))
                },
            )
            .when_some(self.playback.playlist.menu(), |this, menu| {
                this.child(self.playlist_menu_overlay(menu, cx))
            })
            .when_some(self.message_ui.menu.archive(), |this, position| {
                this.child(self.archive_menu_overlay(position, cx))
            })
            .when_some(self.admin.community.flow.row_menu, |this, menu| {
                this.child(self.community_row_menu_overlay(menu, cx))
            })
            .when_some(self.message_ui.menu.folder_tab(), |this, menu| {
                this.child(self.folder_tab_menu_overlay(menu, cx))
            })
            // Slice CL: floating peek preview — read-only recent
            // messages beside the pressed chat-list row. Rendered above
            // the row menu; any click or the long-press release closes
            // it.
            .when_some(self.message_ui.menu.peek(), |this, preview| {
                this.child(self.chat_preview_overlay(preview, cx))
            })
            // The copy menu of a phone number, card number, date or TON
            // address, and the tooltip of a text link; above the Instant
            // View reader, whose links open them too.
            .when_some(self.link_popup_overlay(cx), |this, overlay| {
                this.child(overlay)
            })
            .when_some(self.link_tooltip_overlay(cx), |this, overlay| {
                this.child(overlay)
            });
        // Middle-click autoscroll: the anchor mark, and any other press
        // ends the mode (`ListWidget::mousePressEvent`).
        let root = self.autoscroll_layer(cx).on(root, cx.weak_entity());
        let root = root.children(self.disk_full_cover(&auth, cx));
        // An agent driving the window: the glow, the ghost cursor and the
        // pill, deferred above everything (`agent_takeover`).
        let root = root
            .children(self.takeover_layer(window, cx))
            .children(self.slices.app_only());
        let root = match image_cache {
            Some(cache) => super::image_budget::CacheScope::new(cache, root).into_any_element(),
            None => root.into_any_element(),
        };
        self.menu_frame_end(window, cx);
        // Back to the scope this draw interrupted; the layout and paint of
        // the root run as the main window's again.
        self.set_window_scope(outer_scope);
        super::chat_window::WindowScope::new(cx.weak_entity(), None, root)
    }
}

impl QuillApp {
    fn show_demo_status_line(&self) -> bool {
        !cfg!(target_arch = "wasm32")
            && self.live.is_none()
            && !self.connection.status_note().is_empty()
            && !self.demo_pins_toast()
            && std::env::var_os("QUILL_DEMO_HIDE_STATUS").is_none()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn title_bar_search_tab_stop(&self, search_open: bool) -> bool {
        if search_open {
            return false;
        }
        if self.list_is_pictures() {
            return true;
        }
        let layout = self.shell_layout();
        let empty_drawer =
            layout.drawer() && self.session().is_none_or(|s| s.open_chat_id().is_none());
        layout.list.is_none()
            || (layout.list_column_hidden()
                && !empty_drawer
                && self.frame.sidebar.pointer() == super::sidebar_reveal::Peek::Off)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn strip_actions(&self, cx: &App) -> crate::ui::chrome::frames::StripActions {
        crate::ui::chrome::frames::StripActions::new(self.chrome(), self.card_glass(cx))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn main_title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let search_open = self.search_is_open();
        main_title_bar(
            self.pane_mode(),
            self.title_control_size(),
            super::main_title_bar::TitleBarSearch {
                open: search_open,
                tab_stop: self.title_bar_search_tab_stop(search_open),
            },
            self.title_bar_update_button(cx),
            // kit Phase 7: the in-window menu bar on Linux/Windows leads
            // the title row (macOS uses the native menu bar installed by
            // `setup_app_menus`).
            (cfg!(not(target_os = "macos")) && self.appearance.show_menu_bar)
                .then(|| self.menu_bar.clone()),
            self.look(),
            self.strip_actions(cx),
            cx,
        )
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn root_title_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.shows_title_bar() {
            Some(self.main_title_bar(cx).into_any_element())
        } else if cfg!(not(target_os = "macos"))
            && self.appearance.show_menu_bar
            && self.menu_bar.read(cx).is_active()
        {
            Some(
                menu_bar_peek_strip(
                    self.menu_bar.clone(),
                    self.control_size(),
                    self.look(),
                    self.strip_actions(cx),
                    cx,
                )
                .into_any_element(),
            )
        } else {
            None
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn root_title_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        Some(
            crate::ui::chrome::frames::wasm_notch_inset(self.look(), cx.theme()).into_any_element(),
        )
    }

    /// Dismisses the main menu bar if it is currently focused or expanded.
    pub(super) fn dismiss_menu_bar_if_active(&mut self, cx: &mut Context<Self>) {
        self.menu_bar.update(cx, |bar, cx| bar.dismiss(cx));
    }
}

mod frame_upkeep;
mod locked_root;
mod status_toast;
mod window_upkeep;
#[cfg(test)]
pub(in crate::ui) use status_toast::pin_toasts_for_tests;
#[allow(unused_imports)]
use status_toast::*;
