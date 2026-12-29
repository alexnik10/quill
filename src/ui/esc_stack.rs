//! The Escape overlay stack.
//!
//! Escape dismisses exactly one layer: the topmost thing that is open. The
//! layers live in one ordered table (topmost first) so a new overlay is one
//! row here instead of a branch somewhere in a long `if` chain that is easy
//! to forget. Kit dialogs (`DialogKind`) close themselves through the kit's
//! own Escape handling; this table is for everything the app draws by hand.
//!
//! The lock screen is deliberately not a row: while locked, Escape does
//! nothing at all (see `QuillApp::dismiss_topmost_layer`).
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use crate::ui::status_note::StatusNote;
use gpui_kit::*;
use quill::lang::{keys, tr};

/// One dismissible layer: how to tell it is open, and how to close it.
pub(super) struct EscLayer {
    /// Used by tests and diagnostics.
    #[cfg_attr(not(test), allow(dead_code))]
    pub name: &'static str,
    pub is_open: fn(&QuillApp) -> bool,
    pub close: fn(&mut QuillApp, &mut Window, &mut Context<QuillApp>),
}

macro_rules! layer {
    ($name:literal, $open:expr, $close:expr) => {
        EscLayer {
            name: $name,
            is_open: $open,
            close: $close,
        }
    };
}

/// Topmost first; the first open layer wins. Order follows paint order in
/// `app_render` (later children paint above earlier ones), with transient
/// popups above the panels they were opened from.
pub(super) static ESC_LAYERS: &[EscLayer] = &[
    layer!(
        "first-run-intro",
        |app| app.first_run.intro_skippable(quill::clock::Instant::now()),
        |app, _, cx| app.skip_first_run_intro(cx)
    ),
    layer!(
        "first-run-style",
        |app| app.first_run.in_style(),
        |app, _, cx| app.finish_first_run(cx)
    ),
    layer!(
        "context-menus",
        |app| app.context_menu_open(),
        |app, _, cx| {
            app.dismiss_context_menus(cx);
        }
    ),
    layer!(
        "link-popup",
        |app| app.chat_ui.link_popup.is_some(),
        |app, _, cx| {
            app.chat_ui.link_popup = None;
            cx.notify();
        }
    ),
    // Slice CL: the peek preview is the most transient layer.
    layer!(
        "chat-preview",
        |app| app.message_ui.menu.peek().is_some(),
        |app, _, cx| app.close_chat_preview(cx)
    ),
    // Drawn in the call windows, not the main window: Esc there closes
    // them (`CALL_WINDOW_LAYERS`). The call panel itself is a live call
    // and never closes on Escape.
    layer!(
        "screen-privacy",
        |app| app.screen_share.chooser.privacy_for().is_some(),
        |app, _, cx| app.close_screen_privacy(cx)
    ),
    layer!(
        "group-call-settings",
        |app| app.settings_open(),
        |app, _, cx| app.close_group_call_settings(cx)
    ),
    layer!(
        "group-call-title",
        |app| app.title_dialog().is_some(),
        |app, _, cx| app.close_group_call_title_dialog(cx)
    ),
    // Phase 9.7: the chat story page paints above the story composer.
    layer!(
        "story-page",
        |app| app.stories.page.is_some(),
        |app, _, cx| app.close_story_page(cx)
    ),
    // The story editor covers the composer while it is in front.
    layer!(
        "story-editor",
        |app| app.story_editor_in_front(),
        |app, window, cx| app.story_editor_escape(window, cx)
    ),
    // Phase 9.3: the story composer is above the story viewer.
    layer!(
        "story-composer",
        |app| app.stories.composer.is_open(),
        |app, _, cx| app.close_story_composer(cx)
    ),
    // The story reply row's voice recording and emoji / sticker / GIF
    // panel close before the viewer does.
    layer!(
        "story-reply-recording",
        |app| app.story_reply_recording_active(),
        |app, _, cx| {
            if app.recording.locked() {
                app.set_note(StatusNote::silent(tr(
                    keys::Q_MISC_RECORDING_IS_LOCKED_UNLOCK_IT,
                )));
                cx.notify();
            } else {
                app.request_discard_recording(cx);
            }
        }
    ),
    layer!(
        "story-reply-panel",
        |app| app.story_reply_panel_active(),
        |app, _, cx| {
            if let Some(open) = app.stories.viewer_ui_mut() {
                open.set_reply_panel(false);
            }
            app.close_media_panel(cx);
        }
    ),
    // Phase 9.1: the story viewer is above the media viewer.
    layer!(
        "story-viewer",
        |app| app.stories.viewer.is_open(),
        |app, _, cx| app.close_story_viewer(cx)
    ),
    layer!(
        "photo-editor",
        |app| app.viewer.photo_editor.is_some(),
        |app, _, cx| app.close_photo_editor(cx)
    ),
    layer!(
        "media-viewer",
        |app| app.viewer.state.is_open(),
        |app, _, cx| app.close_media_viewer(cx)
    ),
    // The window's page layers are under the viewers they open.
    layer!(
        "instant-view",
        |app| app.live.as_ref().is_some_and(|live| live
            .driver
            .session
            .messages
            .instant_view
            .is_some()),
        |app, _, cx| {
            if let Some(live) = app.live.as_mut() {
                live.driver.session.messages.instant_view = None;
            }
            cx.notify();
        }
    ),
    layer!(
        "profile-modal",
        |app| app.profile_modal_active(),
        |app, _, cx| app.close_profile_modal(cx)
    ),
    layer!(
        "earn-layer",
        |app| app.earn_layer_open(),
        |app, window, cx| app.earn_layer_escape(window, cx)
    ),
    layer!("country-box", |app| app.country_box_open(), |app, _, cx| {
        app.close_open_country_boxes(cx)
    }),
    // Slice P1: the checkout and receipt dialogs.
    layer!(
        "payment-dialog",
        |app| app.payments.dialog.is_some(),
        |app, _, cx| app.close_payment_dialog(cx)
    ),
    layer!(
        "payment-receipt",
        |app| app
            .session()
            .is_some_and(|session| session.payments.receipt.is_open()),
        |app, _, cx| app.close_payment_receipt(cx)
    ),
    // MED2: Esc never discards a recording silently. With the confirm row
    // open, Esc dismisses it and keeps recording; otherwise Esc opens the
    // confirm row (locked recordings ignore Esc beyond a hint).
    layer!(
        "record-discard-confirm",
        |app| app.recording.discard_confirming() && app.recording_here(),
        |app, _, cx| app.keep_recording(cx)
    ),
    layer!("recording", |app| app.recording_here(), |app, _, cx| {
        if app.recording.locked() {
            app.set_note(StatusNote::silent(tr(
                keys::Q_MISC_RECORDING_IS_LOCKED_UNLOCK_IT,
            )));
            cx.notify();
        } else {
            app.request_discard_recording(cx);
        }
    }),
    layer!("gif-panel", |app| app.gif_panel_open(), |app, _, cx| app
        .close_gif_panel(cx)),
    layer!(
        "sticker-panel",
        |app| app.sticker_panel_open(),
        |app, _, cx| app.close_sticker_panel(cx)
    ),
    // Devices page: Esc cancels a pending terminate confirmation first,
    // then leaves a session's details.
    layer!("sessions", |app| app.sessions_layer_open(), |app, _, cx| {
        app.close_sessions_top(cx)
    }),
    // Slice S3: privacy peels one level per press (picker, exceptions,
    // then the editor), like TGX's back stack.
    layer!(
        "privacy",
        |app| app.privacy.layer.is_open(),
        |app, _, cx| app.close_privacy_top(cx)
    ),
    layer!(
        "mute-menu",
        |app| app.notify.mute_box().is_some(),
        |app, _, cx| app.close_mute_menu(cx)
    ),
    // Phase B4: the TTL picker.
    layer!(
        "ttl-picker",
        |app| app.notify.ttl_picker().is_some(),
        |app, _, cx| {
            app.close_ttl_picker();
            cx.notify();
        }
    ),
    layer!(
        "sponsored-report",
        |app| app.session().is_some_and(|session| session
            .messages
            .sponsored_report
            .flight()
            .is_some()),
        |app, _, cx| app.dismiss_sponsored_report_ui(cx)
    ),
    layer!("send-as", |app| app.chat_ui.send_as_open, |app, _, cx| {
        app.chat_ui.send_as_open = false;
        cx.notify();
    }),
    layer!(
        "reply-panels",
        |app| app.chat_ui.reply_panel() != crate::ui::reply_options_ui::ReplyPanel::None,
        |app, window, cx| app.close_reply_panels(window, cx)
    ),
    layer!(
        "forward-picker",
        |app| app.share.forward.picker_open(),
        |app, window, cx| app.close_forward_picker(window, cx)
    ),
    // The chat list peeking over the conversation (`sidebar_reveal`).
    layer!(
        "sidebar-peek",
        |app| app.frame.sidebar.pointer() != super::sidebar_reveal::Peek::Off,
        |app, window, cx| app.dismiss_sidebar_peek(window, cx)
    ),
    // Slice media-shared-gallery: above the chat-search layer (the row-click
    // jump closes the gallery into a chat search).
    layer!(
        "shared-media",
        |app| app.session().is_some_and(|session| {
            session.media.shared_media.open()
                || session.media.shared_media.playlist_user().is_some()
        }),
        |app, _, cx| {
            // Esc leaves the Playlist page first, back to the gallery.
            if app
                .session()
                .is_some_and(|session| session.media.shared_media.playlist_user().is_some())
            {
                app.close_playlist_ui(cx);
            } else {
                app.close_shared_media_ui(cx);
            }
        }
    ),
    layer!(
        "pinned-messages",
        |app| app.open_pinned_view_chat().is_some(),
        |app, _, cx| app.close_pinned_messages_view(cx)
    ),
    layer!(
        "chat-search-list",
        |app| app.chat_search_is_open()
            && app
                .session()
                .is_some_and(|session| session.search.chat_search.list_shown()),
        |app, _, cx| app.fold_chat_search_list(cx)
    ),
    layer!(
        "chat-search",
        |app| app.chat_search_is_open(),
        |app, window, cx| app.close_chat_search_ui(window, cx)
    ),
    layer!("search", |app| app.search_is_open(), |app, window, cx| {
        let query = app.search_ui.input.read(cx).value().to_string();
        if query.trim().is_empty() {
            app.close_search_ui(window, cx);
        } else {
            app.search_ui
                .input
                .update(cx, |input, cx| input.set_value("", window, cx));
            app.sync_search_query("", cx);
        }
    }),
    layer!(
        "chat-select",
        |app| app.selecting_chats(),
        |app, window, cx| {
            let in_sidebar = app.focus_sidebar.contains_focused(window, cx);
            app.exit_select_mode(cx);
            if in_sidebar {
                app.focus_chat_list(window, cx);
            }
        }
    ),
    // Selection mode first: Escape leaves it before a reply or edit header
    // goes (tdesktop `HistoryWidget::escape`).
    layer!(
        "selection-mode",
        |app| app
            .session()
            .and_then(|session| session.open_chat_id())
            .is_some_and(|chat| app.selecting_in(chat)),
        |app, window, cx| app.end_selection(window, cx)
    ),
    layer!(
        "pending-reply",
        |app| app.chat_ui.has_reply(),
        |app, _, cx| app.clear_reply(cx)
    ),
    layer!(
        "pending-edit",
        |app| app.chat_ui.is_editing(),
        |app, window, cx| app.request_cancel_edit(window, cx)
    ),
    layer!(
        "pending-forward",
        |app| app.share.forward.is_some(),
        |app, window, cx| app.clear_forward(window, cx)
    ),
    layer!(
        "forward-result",
        |app| app.chat_ui.forward_result.is_some(),
        |app, _, cx| {
            app.chat_ui.forward_result = None;
            app.set_note(StatusNote::silent(tr(
                keys::Q_MISC_FORWARD_RESULT_DISMISSED,
            )));
            cx.notify();
        }
    ),
    // Side panels beside the conversation go last: they are not modal.
    layer!(
        "downloads-panel",
        |app| app.downloads_panel_open(),
        |app, _, cx| {
            app.close_downloads_panel();
            cx.notify();
        }
    ),
    layer!(
        "info-panel",
        |app| !app.profile_modal_active()
            && app
                .session()
                .is_some_and(|session| session.users_state.open_info_panel.is_some()),
        |app, _, cx| app.close_info_panel(cx)
    ),
    // What a settings page has open inside it (`settings_window/views.rs`).
    // Last: every box and popup drawn over Settings closes before it.
    layer!(
        "settings-view",
        |app| app.settings_view().is_some(),
        |app, _, cx| app.close_settings_view(cx)
    ),
    // Last: after everything else Escape closes, back to all messages.
    layer!(
        "saved-tag-filter",
        |app| app.filtered_tag().is_some(),
        |app, _, cx| app.saved_back(cx)
    ),
];

/// The layers the chat list and the chat draw. Settings takes their place,
/// so while it is open they are out of sight, and its Escape and its typing
/// leave them as they are. "Reply in Another Chat"'s chooser is a dialog,
/// drawn over Settings, so `reply-panels` counts only without it
/// ([`QuillApp::behind_settings`]).
const UNDER_SETTINGS_LAYERS: &[&str] = &[
    "record-discard-confirm",
    "recording",
    "gif-panel",
    "sponsored-report",
    "send-as",
    "reply-panels",
    "sidebar-peek",
    "shared-media",
    "pinned-messages",
    "chat-search-list",
    "chat-search",
    "search",
    "chat-select",
    "selection-mode",
    "pending-reply",
    "pending-edit",
    "pending-forward",
    "forward-result",
    "saved-tag-filter",
    "downloads-panel",
    "info-panel",
];

/// Layers the menu bar (`Alt`/`F10`, Windows and Linux) opens over: panels
/// beside the conversation, searches, message selection and the composer's
/// reply/edit/forward banners leave the window in use, unlike a modal or a
/// popup. Every other layer keeps the bar shut, so a new layer blocks it
/// unless it is listed here. The onboarding's layers are here only because
/// `first_run_active` blocks the bar for the whole onboarding.
const MENU_BAR_OPEN_LAYERS: &[&str] = &[
    "first-run-intro",
    "first-run-style",
    "settings-view",
    "sidebar-peek",
    "shared-media",
    "chat-search-list",
    "chat-search",
    "search",
    "chat-select",
    "selection-mode",
    "pending-reply",
    "pending-edit",
    "pending-forward",
    "forward-result",
    "saved-tag-filter",
    "downloads-panel",
    "info-panel",
];

/// Right-column conversation and composer panels that block the menu bar
/// (absent from [`MENU_BAR_OPEN_LAYERS`]) but leave the left sidebar uncovered,
/// so folder tabs, the stories strip, and chat-list rows stay interactive.
const SIDEBAR_OPEN_CONVERSATION_LAYERS: &[&str] = &[
    "pinned-messages",
    "gif-panel",
    "sticker-panel",
    "recording",
    "record-discard-confirm",
    "send-as",
    "reply-panels",
];

/// Layers that leave message history visible and interactive; every other
/// layer blocks history AccessKit actions and keyboard context menus.
const HISTORY_OPEN_LAYERS: &[&str] = &[
    "recording",
    "record-discard-confirm",
    "shared-media",
    "chat-search",
    "search",
    "chat-select",
    "selection-mode",
    "pending-reply",
    "pending-edit",
    "pending-forward",
    "forward-result",
    "saved-tag-filter",
    "downloads-panel",
    "info-panel",
];

/// Layers that give focus back to whatever had it before they opened.
const FOCUS_RETURN_LAYERS: &[&str] = &[
    "profile-modal",
    "earn-layer",
    "gif-panel",
    "sticker-panel",
    "reply-panels",
    "forward-picker",
];

/// Bookkeeping for [`QuillApp::track_layer_focus`]. Weak handles only: a
/// strong one would keep a closed dialog's focus handle alive.
pub(super) enum LayerFocus {
    /// No tracked layer was open at the last frame; `base` is the focus
    /// then.
    Closed { base: Option<WeakFocusHandle> },
    /// A tracked layer was open at the last frame; `base` is the focus
    /// before the first of them, `focus` the focus now.
    Open {
        base: Option<WeakFocusHandle>,
        focus: Option<WeakFocusHandle>,
    },
}

impl Default for LayerFocus {
    fn default() -> Self {
        LayerFocus::Closed { base: None }
    }
}

impl QuillApp {
    /// Whether a tracked layer is open in the window in place. A chat
    /// window counts only the layers it draws (`WINDOW_LAYERS`).
    fn focus_return_layer_open(&self) -> bool {
        let in_window = self.windows.in_window();
        self.pickers.media_panel.is_open()
            || ESC_LAYERS.iter().any(|layer| {
                FOCUS_RETURN_LAYERS.contains(&layer.name)
                    && (!in_window || WINDOW_LAYERS.contains(&layer.name))
                    && (layer.is_open)(self)
            })
    }

    /// One shared focus return for the hand-drawn layers. Runs every frame:
    /// while no tracked layer is open it remembers the focused element; when
    /// the last one closes, focus goes back there unless the close path
    /// already moved it somewhere on purpose (context menus do the same).
    pub(super) fn track_layer_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.focus_return_layer_open();
        let focused = window.focused(cx);
        let weak = |handle: Option<FocusHandle>| handle.map(|handle| handle.downgrade());
        let before = std::mem::take(&mut self.frame.menu.layers);
        self.frame.menu.layers = match (open, before) {
            (true, LayerFocus::Closed { base } | LayerFocus::Open { base, .. }) => {
                LayerFocus::Open {
                    base,
                    focus: weak(focused),
                }
            }
            (false, LayerFocus::Open { base, focus }) => {
                let open_focus = focus.and_then(|weak| weak.upgrade());
                let untouched = focused.is_none() || focused == open_focus;
                let base = base.and_then(|weak| weak.upgrade());
                if untouched && let Some(base) = base {
                    window.focus(&base, cx);
                }
                LayerFocus::Closed {
                    base: weak(window.focused(cx)),
                }
            }
            (false, LayerFocus::Closed { .. }) => LayerFocus::Closed {
                base: weak(focused),
            },
        };
    }
}

/// The layers a chat window draws (`chat_window::body`): Escape in a chat
/// window closes the topmost of these, and never the main window's panels,
/// pages or the story viewer.
pub(super) static WINDOW_LAYERS: &[&str] = &[
    "instant-view",
    "context-menus",
    "link-popup",
    "photo-editor",
    "media-viewer",
    "record-discard-confirm",
    "recording",
    "gif-panel",
    "send-as",
    "reply-panels",
    "forward-picker",
    "pinned-messages",
    "chat-search",
    "selection-mode",
    "pending-reply",
    "pending-edit",
    "pending-forward",
    "forward-result",
    "saved-tag-filter",
];

/// The layers drawn in a call window: the screen privacy box (over the
/// 1:1 call or the video chat window) and the video chat's Settings and
/// rename boxes. Esc in that window closes them
/// (`group_call_window_escape`, `CallWindowRoot`); the main window's
/// Escape never does, since the box is out of its sight.
pub(super) static CALL_WINDOW_LAYERS: &[&str] =
    &["screen-privacy", "group-call-settings", "group-call-title"];

impl QuillApp {
    /// Escape in a chat window, with its state in place: close the
    /// topmost of its layers ([`WINDOW_LAYERS`]). Returns whether one was
    /// closed. The lock screen swallows Escape here too.
    pub(super) fn dismiss_window_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // A popover's Escape is its own (`escape_belongs_to_popover`).
        if self.account.passcode.is_locked() || escape_belongs_to_popover(window) {
            return false;
        }
        let Some(layer) = ESC_LAYERS
            .iter()
            .filter(|layer| WINDOW_LAYERS.contains(&layer.name))
            .find(|layer| (layer.is_open)(self))
        else {
            return false;
        };
        (layer.close)(self, window, cx);
        true
    }

    /// Whether the open Settings hides `layer`.
    fn behind_settings(&self, layer: &str) -> bool {
        self.settings.open()
            && UNDER_SETTINGS_LAYERS.contains(&layer)
            && !(layer == "reply-panels" && self.reply_chooser_open())
    }

    /// The main window's topmost open layer in sight, if any.
    pub(super) fn topmost_esc_layer(&self) -> Option<&'static EscLayer> {
        ESC_LAYERS
            .iter()
            .filter(|layer| !CALL_WINDOW_LAYERS.contains(&layer.name))
            .filter(|layer| !self.behind_settings(layer.name))
            .find(|layer| (layer.is_open)(self))
    }

    /// Whether a main-window layer that keeps the menu bar shut is open:
    /// a modal, a popup or a viewer (any layer not in
    /// [`MENU_BAR_OPEN_LAYERS`]).
    pub(super) fn menu_bar_blocking_layer_open(&self) -> bool {
        ESC_LAYERS.iter().any(|layer| {
            !CALL_WINDOW_LAYERS.contains(&layer.name)
                && !MENU_BAR_OPEN_LAYERS.contains(&layer.name)
                && (layer.is_open)(self)
        })
    }

    /// Whether a main-window layer that covers the left sidebar is open:
    /// any non-call layer outside [`MENU_BAR_OPEN_LAYERS`] and
    /// [`SIDEBAR_OPEN_CONVERSATION_LAYERS`].
    pub(super) fn sidebar_blocking_layer_open(&self) -> bool {
        ESC_LAYERS.iter().any(|layer| {
            !CALL_WINDOW_LAYERS.contains(&layer.name)
                && !MENU_BAR_OPEN_LAYERS.contains(&layer.name)
                && !SIDEBAR_OPEN_CONVERSATION_LAYERS.contains(&layer.name)
                && (layer.is_open)(self)
        })
    }

    /// Whether a layer that covers or replaces the active window's message
    /// history is open. Secondary chat windows check only [`WINDOW_LAYERS`].
    pub(super) fn history_blocking_layer_open(&self) -> bool {
        let in_window = self.windows.in_window();
        ESC_LAYERS.iter().any(|layer| {
            let applies = if in_window {
                WINDOW_LAYERS.contains(&layer.name)
            } else {
                !CALL_WINDOW_LAYERS.contains(&layer.name)
            };
            applies && !HISTORY_OPEN_LAYERS.contains(&layer.name) && (layer.is_open)(self)
        })
    }

    /// Escape: close the topmost open layer and nothing else. Returns
    /// whether a layer was closed. The lock screen swallows Escape.
    pub(super) fn dismiss_topmost_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.account.passcode.is_locked() {
            return false;
        }
        let Some(layer) = self.topmost_esc_layer() else {
            return false;
        };
        (layer.close)(self, window, cx);
        true
    }
}

/// Whether the key focus is inside an open kit popup (a popover, a menu, a
/// color picker, a `Select`'s list): its own Escape (`Cancel`) closes it,
/// and nothing under it. The app's context-free Escape binding outranks
/// that, so it hands the key on (`cx.propagate()`) to the popup's binding.
/// A closed `Select` that only holds the focus does not take the key.
pub(super) fn escape_belongs_to_popover(window: &Window) -> bool {
    let stack = window.context_stack();
    let inside = |name| stack.iter().any(|context| context.contains(name));
    inside("PopoverContent") || (inside("Select") && inside("List"))
}

#[cfg(test)]
mod table_tests {
    #[test]
    fn every_window_layer_is_a_layer() {
        for name in super::WINDOW_LAYERS
            .iter()
            .chain(super::CALL_WINDOW_LAYERS)
            .chain(super::MENU_BAR_OPEN_LAYERS)
            .chain(super::SIDEBAR_OPEN_CONVERSATION_LAYERS)
            .chain(super::HISTORY_OPEN_LAYERS)
            .chain(super::FOCUS_RETURN_LAYERS)
            .chain(super::UNDER_SETTINGS_LAYERS)
        {
            assert!(
                super::ESC_LAYERS.iter().any(|layer| layer.name == *name),
                "{name} is not an Escape layer"
            );
        }
    }

    #[test]
    fn layer_names_are_unique() {
        let mut names: Vec<_> = super::ESC_LAYERS.iter().map(|layer| layer.name).collect();
        let total = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), total, "duplicate Escape layer name");
    }

    /// The overlays that used to have a close button but no Escape path.
    #[test]
    fn previously_missing_overlays_are_listed() {
        let names: Vec<_> = super::ESC_LAYERS.iter().map(|layer| layer.name).collect();
        for needed in [
            "privacy",
            "story-page",
            "group-call-title",
            "photo-editor",
            "link-popup",
            "instant-view",
            "context-menus",
            "downloads-panel",
            "info-panel",
        ] {
            assert!(names.contains(&needed), "missing Escape layer {needed}");
        }
    }
}

/// End-to-end: real Escape keystrokes through GPUI's dispatcher into a demo
/// `QuillApp` (needs the `demo-capture` feature for gpui-kit's test support).
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod dispatch_tests {
    use crate::ui::app::QuillApp;
    use crate::ui::keybindings::bind_keys;
    use crate::ui::screenshot_demo::ScreenshotDemo;
    use crate::ui::shell::QuillShell;
    use gpui_kit::component::Root;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{
        AppContext, Entity, Focusable, TestAppContext, VisualTestContext, point, px, size,
    };
    use quill::ids::ChatId;

    fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
        cx.update(gpui_kit::init);
        cx.update(bind_keys);
        let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
        let slot_in = slot.clone();
        let handle = cx.open_window(size(px(1100.), px(700.)), move |window, cx| {
            let view = cx.new(|cx| {
                QuillApp::new_with_demo(
                    window,
                    cx,
                    None,
                    Some(ScreenshotDemo::named("ready-chats")),
                )
            });
            *slot_in.borrow_mut() = Some(view.clone());
            let focus = view.focus_handle(cx);
            window.focus(&focus, cx);
            let shell = cx.new(|_| QuillShell::new(view));
            Root::new(shell, window, cx)
        });
        let app: Entity<QuillApp> = slot.borrow().clone().unwrap();
        let vcx = VisualTestContext::from_window(handle.into(), cx);
        (app, vcx)
    }

    fn top(app: &Entity<QuillApp>, cx: &mut VisualTestContext) -> Option<&'static str> {
        app.read_with(cx, |app, _| app.topmost_esc_layer().map(|l| l.name))
    }

    fn any_rule() -> crate::ui::privacy::PrivacyEditorTarget {
        crate::ui::privacy::PrivacyEditorTarget::Rule(
            quill::telegram::requests_privacy::PrivacySettingKey::ShowStatus,
        )
    }

    type Opener = fn(&mut QuillApp, &mut gpui_kit::Window, &mut gpui_kit::Context<QuillApp>);

    /// One opener per hand-drawn overlay, with the layer name it must show.
    fn openers() -> Vec<(&'static str, Opener)> {
        vec![
            ("privacy", |app, _, _| {
                app.privacy.layer.open_editor(any_rule())
            }),
            ("privacy", |app, _, _| {
                app.privacy
                    .layer
                    .open_exceptions(any_rule(), crate::ui::privacy::PrivacyExceptionKind::Always);
                app.privacy
                    .layer
                    .open_exception_picker(crate::ui::privacy_layer::ExceptionPicker::Contacts);
            }),
            ("story-page", |app, window, cx| {
                app.stories.page =
                    Some(crate::ui::story_page::StoryPage::new(ChatId(1), window, cx));
            }),
            ("link-popup", |app, _, _| {
                app.chat_ui.link_popup = Some(crate::ui::entity_links::LinkPopup {
                    position: point(px(10.), px(10.)),
                    link: quill::text::LinkTarget::Mention("@x".into()),
                });
            }),
            ("context-menus", |app, _, _| {
                app.message_ui.menu.open_archive(point(px(10.), px(10.)));
            }),
            ("downloads-panel", |app, _, _| {
                app.chat_list.downloads_panel_open = true;
            }),
        ]
    }

    #[gpui_kit::test]
    fn escape_closes_each_overlay(cx: &mut TestAppContext) {
        let (app, mut vcx) = new_app(cx);
        let vcx = &mut vcx;
        for (name, open) in openers() {
            app.update_in(vcx, open);
            assert_eq!(top(&app, vcx), Some(name), "{name} should be on top");
            vcx.simulate_keystrokes("escape");
            // The privacy picker peels first, then the exceptions list, then
            // the editor: one press each.
            for _ in 0..3 {
                if top(&app, vcx) == Some("privacy") {
                    vcx.simulate_keystrokes("escape");
                }
            }
            assert_eq!(top(&app, vcx), None, "Escape should close {name}");
        }
    }

    /// Sweep 09-053: the Downloads panel is the screen's, so an account
    /// coming back on screen finds it closed.
    #[gpui_kit::test]
    fn the_downloads_panel_starts_closed_on_a_replaced_screen(cx: &mut TestAppContext) {
        let (app, mut vcx) = new_app(cx);
        let vcx = &mut vcx;
        app.update_in(vcx, |app, _, _| app.chat_list.downloads_panel_open = true);
        assert_eq!(top(&app, vcx), Some("downloads-panel"));
        app.update_in(vcx, |app, window, cx| app.replace_screen(window, cx));
        assert_eq!(top(&app, vcx), None);
    }

    /// The video chat window's boxes are drawn in that window: the main
    /// window's Escape leaves them alone and closes its own layer.
    #[gpui_kit::test]
    fn main_window_escape_skips_the_call_windows_boxes(cx: &mut TestAppContext) {
        let (app, mut vcx) = new_app(cx);
        let vcx = &mut vcx;
        app.update_in(vcx, |app, window, cx| {
            if let Some(session) = app.demo_session.as_mut() {
                session.calls.active_group_call = Some(quill::state::ActiveGroupCall::fresh(77));
            }
            app.open_call_box(crate::ui::group_call_state::CallBox::Rename(
                crate::ui::dialogs::group_call::GroupCallTitleDialog::new(window, cx, "x"),
            ));
            app.screen_share.chooser = crate::ui::screen_share_state::Chooser::PrivacyBox(
                crate::ui::screen_share_state::ChooserTarget {
                    for_call: crate::ui::screen_share_state::ScreenFor::Group,
                    group_call: Some(77),
                },
            );
            app.stories.page = Some(crate::ui::story_page::StoryPage::new(ChatId(1), window, cx));
        });
        assert_eq!(top(&app, vcx), Some("story-page"));
        vcx.simulate_keystrokes("escape");
        assert_eq!(top(&app, vcx), None, "the main window's own layer closed");
        app.read_with(vcx, |app, _| {
            assert!(app.title_dialog().is_some());
            assert!(app.screen_share.chooser.privacy_for().is_some());
        });
    }

    #[gpui_kit::test]
    fn escape_closes_only_the_topmost(cx: &mut TestAppContext) {
        let (app, mut vcx) = new_app(cx);
        let vcx = &mut vcx;
        app.update_in(vcx, |app, window, cx| {
            app.privacy.layer.open_editor(any_rule());
            app.stories.page = Some(crate::ui::story_page::StoryPage::new(ChatId(1), window, cx));
            app.chat_ui.link_popup = Some(crate::ui::entity_links::LinkPopup {
                position: point(px(10.), px(10.)),
                link: quill::text::LinkTarget::Mention("@x".into()),
            });
        });
        assert_eq!(top(&app, vcx), Some("link-popup"));
        vcx.simulate_keystrokes("escape");
        assert_eq!(top(&app, vcx), Some("story-page"));
        assert!(app.read_with(vcx, |app, _| app.privacy.layer.editor().is_some()));
        vcx.simulate_keystrokes("escape");
        assert_eq!(top(&app, vcx), Some("privacy"));
        vcx.simulate_keystrokes("escape");
        assert_eq!(top(&app, vcx), None);
    }

    #[gpui_kit::test]
    fn lock_screen_ignores_escape(cx: &mut TestAppContext) {
        let (app, mut vcx) = new_app(cx);
        let vcx = &mut vcx;
        app.update_in(vcx, |app, _, _| {
            app.privacy.layer.open_editor(any_rule());
            app.account.passcode.force_locked(true);
        });
        vcx.simulate_keystrokes("escape");
        let (still_open, still_locked) = app.read_with(vcx, |app, _| {
            (
                app.privacy.layer.editor().is_some(),
                app.account.passcode.is_locked(),
            )
        });
        assert!(still_open, "Escape must not touch layers under the lock");
        assert!(still_locked, "Escape must never unlock");
    }

    /// Kit dialogs close through the kit's own Escape handling and clear
    /// the app flag via `on_close`.
    #[gpui_kit::test]
    fn escape_closes_kit_dialogs(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        cx.update(bind_keys);
        let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
        let slot_in = slot.clone();
        let handle = cx.open_window(size(px(1100.), px(700.)), move |window, cx| {
            let view = cx.new(|cx| {
                QuillApp::new_with_demo(
                    window,
                    cx,
                    None,
                    Some(ScreenshotDemo::named("ready-chats")),
                )
            });
            *slot_in.borrow_mut() = Some(view.clone());
            let shell = cx.new(|_| QuillShell::new(view));
            Root::new(shell, window, cx)
        });
        let app: Entity<QuillApp> = slot.borrow().clone().unwrap();
        let flags: [(&str, fn(&mut QuillApp), fn(&QuillApp) -> bool); 3] = [
            (
                "marketplace",
                // box-host: a test sets the flag directly
                |a| {
                    a.payments
                        .marketplace
                        .open_for(quill::ids::ChatId(1), false);
                },
                |a| a.payments.marketplace.is_open(),
            ),
            (
                "passcode settings",
                // box-host: a test sets the flag directly
                |a| a.account.passcode.panel = Some(Default::default()),
                |a| a.account.passcode.is_open(),
            ),
            (
                "file open warning",
                |a| {
                    // box-host: a test sets the flag directly
                    a.privacy.extra.file_open = Some(crate::ui::privacy_extra::FileOpenConfirm {
                        path: std::path::PathBuf::from("setup.bin"),
                        warning: quill::file_prefs::OpenWarning::Executable,
                        remember: false,
                    });
                },
                |a| a.privacy.extra.file_open.is_some(),
            ),
        ];
        for (name, set, get) in flags {
            cx.update_window(handle.into(), |_, window, cx| {
                app.update(cx, |a, cx| {
                    set(a);
                    cx.notify();
                });
                window.render_frame(cx);
                window.press("escape", cx);
            })
            .unwrap();
            cx.update(|cx| assert!(!get(app.read(cx)), "Escape should close the {name}"));
        }
    }
}

/// Closing each surface lets go of what opening it made.
#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "entity_leaks_tests.rs"]
pub(super) mod entity_leaks_tests;
