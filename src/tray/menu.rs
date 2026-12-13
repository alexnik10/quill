//! The tray icon's menu: what it offers, in which words, and what a click
//! on it asks for. The same on every platform (tdesktop's tray menu:
//! Open / Disable notifications / Quit, plus Quill's lock and sounds rows);
//! the backends in `super` and [`crate::tray_sni`] only draw it.
//!
//! A click arrives on whatever thread and in whatever native callback the
//! OS uses, so it only records a [`TrayAction`] and pokes
//! `wake::CHROME`; the UI's chrome loop runs it later, never from inside
//! the callback.

use crate::lang::{keys, tr};
use crate::state::Session;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Open,
    /// Lock behind the local passcode (opens the passcode settings when
    /// none is set).
    Lock,
    /// tdesktop tray "Disable notifications" / "Enable notifications".
    ToggleNotifications,
    /// Quill's "Disable/Enable notification sounds" (tdesktop "Play sound").
    ToggleSounds,
    /// Quit for good: never hides to the tray, whatever closing does.
    Quit,
}

/// The tray menu's two notification toggles: shown with the labels of the
/// settings they flip, or left out while Quill is locked (tdesktop hides
/// the notifications toggle under the lock; a locked Quill changes no
/// setting).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayToggles {
    Hidden,
    Shown { notifications: bool, sounds: bool },
}

impl TrayToggles {
    /// The toggles for the account on screen: none while `locked`.
    pub fn for_session(session: Option<&Session>, locked: bool) -> Self {
        if locked {
            return TrayToggles::Hidden;
        }
        TrayToggles::Shown {
            notifications: session.is_none_or(|s| s.settings.desktop_notifications),
            sounds: session.is_none_or(|s| s.settings.inapp_sounds_enabled),
        }
    }
}

/// Tray menu label of the notifications toggle: what a click does to it.
pub fn notifications_label(enabled: bool) -> &'static str {
    if enabled {
        tr(keys::Q_MISC_DISABLE_NOTIFICATIONS)
    } else {
        tr(keys::Q_MISC_ENABLE_NOTIFICATIONS)
    }
}

/// Tray menu label of the notification sounds toggle.
pub fn sounds_label(enabled: bool) -> &'static str {
    if enabled {
        tr(keys::Q_MISC_DISABLE_NOTIFICATION_SOUNDS)
    } else {
        tr(keys::Q_MISC_ENABLE_NOTIFICATION_SOUNDS)
    }
}

/// The labels of the two toggles while they are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToggleTexts {
    pub notifications: &'static str,
    pub sounds: &'static str,
}

/// Every label of the tray menu in the interface language. Built on each
/// tray sync, so a language switch or a flipped toggle reaches the menu
/// already up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrayMenuTexts {
    pub open: &'static str,
    pub lock: &'static str,
    /// None while the toggles are left out.
    pub toggles: Option<ToggleTexts>,
    pub quit: &'static str,
}

impl TrayMenuTexts {
    pub fn new(toggles: TrayToggles) -> Self {
        Self {
            open: tr(keys::Q_MISC_OPEN_QUILL),
            lock: tr(keys::Q_PREFS_LOCK_QUILL),
            toggles: match toggles {
                TrayToggles::Hidden => None,
                TrayToggles::Shown {
                    notifications,
                    sounds,
                } => Some(ToggleTexts {
                    notifications: notifications_label(notifications),
                    sounds: sounds_label(sounds),
                }),
            },
            quit: tr(keys::Q_MISC_QUIT_QUILL),
        }
    }
}

/// Ids of the native menu's items (`tray-icon` on macOS and Windows).
pub const OPEN_ID: &str = "quill-tray-open";
pub const LOCK_ID: &str = "quill-tray-lock";
pub const NOTIFICATIONS_ID: &str = "quill-tray-notifications";
pub const SOUNDS_ID: &str = "quill-tray-sounds";
pub const QUIT_ID: &str = "quill-tray-quit";

/// The action of the native menu item `id`; none for an id not Quill's.
pub fn menu_action(id: &str) -> Option<TrayAction> {
    match id {
        OPEN_ID => Some(TrayAction::Open),
        LOCK_ID => Some(TrayAction::Lock),
        NOTIFICATIONS_ID => Some(TrayAction::ToggleNotifications),
        SOUNDS_ID => Some(TrayAction::ToggleSounds),
        QUIT_ID => Some(TrayAction::Quit),
        _ => None,
    }
}
