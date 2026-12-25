//! What a settings page opens inside itself, and the one way back out of
//! it. The back arrow and Escape both go through `settings_back`, so they
//! take the same step. Ordinary dialogs are not here: they close themselves
//! (`register_dialogs!`), as the privacy rule editor does (`ESC_LAYERS`).
//!
//! Going back is the view's own Cancel: nothing is saved. tdesktop's
//! `AutoDownloadBox` does the same: Escape is `closeBox()`
//! (`BoxLayerWidget::keyPressEvent`, lib_ui `box_layer_widget.cpp`), which
//! is its Cancel button; only Save writes (`auto_download_box.cpp`).

use super::{NARROW, QuillApp};
use crate::ui::dialogs::auto_download::AutoDownloadEditor;
use crate::ui::dialogs::data_extra::NetworkReset;
use crate::ui::dialogs::local_storage::StorageClear;
use crate::ui::notification_settings::SoundPickerTarget;
use gpui_kit::*;
use quill::settings::{AutoDownloadOverride, AutoDownloadSource};
use quill::settings_catalog::Page;
use quill::telegram::envelope::NotificationSettingsScope;

/// The name of the views' row in `ESC_LAYERS`.
pub(in crate::ui) const VIEW_LAYER: &str = "settings-view";

/// A thing open inside the page on screen, with what it was opened for.
/// Read from the state that draws it, never stored.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::ui) enum SettingsView {
    /// The chat picker over an automatic media download box.
    DownloadPicker(AutoDownloadOverride),
    /// The automatic media download box, in the page's place.
    DownloadBox(AutoDownloadSource),
    /// "Clear cache?" under the storage usage.
    StorageClear(StorageClear),
    /// "Reset statistics?" under the network usage.
    NetworkReset,
    /// The contacts to block from, under the blocked users.
    BlockPicker,
    /// "Unblock?" on a blocked user's row.
    Unblock(i64),
    /// "Reset all notifications?".
    NotificationsReset,
    /// A notification default's sound list.
    SoundPicker(SoundPickerTarget),
    /// A chat type's notification exceptions.
    Exceptions(NotificationSettingsScope),
    /// The camera scan, or the question whether to link the device.
    DeviceLink,
    /// "Delete this wallpaper?".
    WallpaperRemove(i64),
}

impl SettingsView {
    /// Whether the view takes the page's place, so the title row is what
    /// leads back. The others sit inside the page, each with its own way
    /// back where it is.
    fn replaces_page(self) -> bool {
        match self {
            Self::DownloadPicker(_) | Self::DownloadBox(_) => true,
            Self::StorageClear(_)
            | Self::NetworkReset
            | Self::BlockPicker
            | Self::Unblock(_)
            | Self::NotificationsReset
            | Self::SoundPicker(_)
            | Self::Exceptions(_)
            | Self::DeviceLink
            | Self::WallpaperRemove(_) => false,
        }
    }
}

impl QuillApp {
    /// Everything open inside the page on screen, innermost first.
    pub(super) fn settings_views(&self) -> Vec<SettingsView> {
        let mut open = Vec::new();
        let Some(page) = self
            .settings
            .page()
            .filter(|_| self.settings.sub().is_none())
        else {
            return open;
        };
        let session = self.session();
        match page {
            Page::DataStorage => {
                match &self.settings.auto_download_editor {
                    AutoDownloadEditor::Picking { draft, which, .. } => open.extend([
                        SettingsView::DownloadPicker(*which),
                        SettingsView::DownloadBox(draft.source),
                    ]),
                    AutoDownloadEditor::Open(draft) => {
                        open.push(SettingsView::DownloadBox(draft.source));
                    }
                    AutoDownloadEditor::Closed => {}
                }
                // Asked on the page, so kept (unseen) while a box covers it.
                if let Some(clear) = self.settings.storage_confirm
                    && session.is_some_and(|s| s.settings.storage_stats.data().is_some())
                {
                    open.push(SettingsView::StorageClear(clear));
                }
                if self.privacy.extra.network_reset == NetworkReset::Confirming
                    && session.is_some_and(|s| s.settings.privacy_data.network.data().is_some())
                {
                    open.push(SettingsView::NetworkReset);
                }
            }
            Page::Privacy => {
                if self.privacy.layer.block_picker_open() {
                    open.push(SettingsView::BlockPicker);
                }
                // A user unblocked elsewhere has no row to ask on.
                if let Some(asked) = self.privacy.layer.unblock_confirm()
                    && session.is_some_and(|s| s.settings.blocked_ids().contains(&asked))
                {
                    open.push(SettingsView::Unblock(asked));
                }
            }
            Page::Notifications => {
                if self.notify.notifications_confirm.is_some() {
                    open.push(SettingsView::NotificationsReset);
                }
                open.extend(
                    self.notify
                        .defaults_sound_picker
                        .map(SettingsView::SoundPicker),
                );
                open.extend(
                    self.notify
                        .defaults_exceptions_scope
                        .map(SettingsView::Exceptions),
                );
            }
            Page::Devices => {
                let link = &self.privacy.device_link;
                if link.is_scanning() || link.is_confirming() {
                    open.push(SettingsView::DeviceLink);
                }
            }
            Page::Appearance => {
                let dark = self
                    .preferences
                    .appearance_applied
                    .as_ref()
                    .is_some_and(|applied| applied.0.is_dark());
                open.extend(
                    self.dialogs
                        .wallpaper_remove
                        .filter(|&id| self.wallpaper_removable(id, dark))
                        .map(SettingsView::WallpaperRemove),
                );
            }
            _ => {}
        }
        open
    }

    /// The innermost view open inside the page on screen.
    pub(in crate::ui) fn settings_view(&self) -> Option<SettingsView> {
        self.settings_views().first().copied()
    }

    /// Close the innermost view as its own Cancel does.
    pub(in crate::ui) fn close_settings_view(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.settings_view() else {
            return;
        };
        match view {
            SettingsView::DownloadPicker(_) => self.settings.auto_download_editor.close_picker(),
            SettingsView::DownloadBox(_) => self.close_auto_download(),
            SettingsView::StorageClear(_) => self.settings.storage_confirm = None,
            SettingsView::NetworkReset => {
                self.privacy.extra.network_reset = NetworkReset::Idle;
            }
            SettingsView::BlockPicker => self.privacy.layer.close_block_picker(),
            SettingsView::Unblock(_) => self.privacy.layer.clear_unblock(),
            SettingsView::NotificationsReset => self.notify.notifications_confirm = None,
            SettingsView::SoundPicker(_) => self.notify.defaults_sound_picker = None,
            SettingsView::Exceptions(_) => self.notify.defaults_exceptions_scope = None,
            SettingsView::DeviceLink => self.clear_device_qr(),
            SettingsView::WallpaperRemove(_) => self.dialogs.wallpaper_remove = None,
        }
        cx.notify();
    }

    /// Whether the title row shows the back arrow.
    pub(super) fn settings_back_shown(&self, narrow: bool) -> bool {
        narrow
            || self.settings.sub().is_some()
            || self
                .settings_view()
                .is_some_and(SettingsView::replaces_page)
    }

    /// One step back: the view inside the page, a subpage to its page, a
    /// page to the list on a narrow window, else out of Settings.
    pub(super) fn settings_back(&mut self, narrow: bool, cx: &mut Context<Self>) {
        if self.settings_view().is_some() {
            self.close_settings_view(cx);
        } else if self.settings.sub().is_some() {
            self.settings.nav = self.settings.nav.without_sub();
        } else if narrow && let Some(page) = self.settings.page() {
            self.leave_settings_page(page);
            self.settings.nav = self.settings.nav.to_list();
        } else {
            self.close_settings();
        }
        cx.notify();
    }

    /// Escape in Settings, wherever the focus is (the focused search field
    /// clears itself first). Whatever paints over Settings goes first; then
    /// the search results, which cover the page and what is open in it; then
    /// one step back.
    pub(in crate::ui) fn settings_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let searching = self.settings_searching(window, cx);
        let covered = searching
            && self
                .topmost_esc_layer()
                .is_some_and(|layer| layer.name == VIEW_LAYER);
        if !covered && self.dismiss_topmost_layer(window, cx) {
            return;
        }
        // A rebinding capture takes the key itself.
        if self.preferences.keybinding.waiting().is_some() {
            return;
        }
        if searching {
            self.clear_settings_search(window, cx);
        } else {
            let narrow = f32::from(window.viewport_size().width) < NARROW;
            self.settings_back(narrow, cx);
        }
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod tests;
