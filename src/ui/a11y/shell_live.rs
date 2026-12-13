//! Edge-triggered live-region announcements for main-window connection and
//! global alert banners (`ShellLiveTracker`).
//!
//! Uses pure enums with `ScreenEpoch` isolation so switching accounts resets
//! account-scoped connection/banner state (preventing false `"Connected"`
//! recovery or suppressed account-level alerts) while preserving process-wide
//! `disk_full` state and producing zero redraw spam.
#![deny(clippy::indexing_slicing)]

use super::super::app::{PaneMode, QuillApp};
use super::super::on_screen::ScreenEpoch;
use super::A11yAnnouncer;
use gpui_kit::SharedString;
use quill::lang::{keys, tr};
use quill::state::ConnectionIndicator;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::ui) enum ConnectionNotice {
    #[default]
    Unseen,
    Offline,
    Banner(&'static str),
    Online,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::ui) enum BannerPresence {
    #[default]
    Absent,
    Shown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::ui) enum DiskNotice {
    #[default]
    Absent,
    Shown(&'static str),
}

/// Main-window banner inputs sampled once per frame for
/// [`ShellLiveTracker::sync_all`].
#[derive(Clone, Copy, Debug)]
pub(in crate::ui) struct ShellLiveInput {
    pub(in crate::ui) epoch: ScreenEpoch,
    pub(in crate::ui) mode: PaneMode,
    pub(in crate::ui) connection: Option<ConnectionIndicator>,
    pub(in crate::ui) frozen: bool,
    pub(in crate::ui) unconfirmed_login: bool,
    pub(in crate::ui) disk_title: Option<&'static str>,
}

/// Tracks the last announced states of main-window global banners so
/// [`A11yAnnouncer`] speaks only on genuine state transitions.
#[derive(Clone, Debug, Default)]
pub(in crate::ui) struct ShellLiveTracker {
    account_epoch: Option<ScreenEpoch>,
    connection: ConnectionNotice,
    frozen: BannerPresence,
    unconfirmed_login: BannerPresence,
    disk_full: DiskNotice,
}

impl ShellLiveTracker {
    /// Reset account-scoped banner memory when the active account's
    /// [`ScreenEpoch`] changes, leaving process-wide `disk_full` untouched.
    ///
    /// When switching away from an already-seen epoch, also clears `announcer`
    /// so the previous account's stale live-region text cannot linger in the
    /// new account's AccessKit tree.
    pub(in crate::ui) fn sync_account_epoch(
        &mut self,
        epoch: ScreenEpoch,
        announcer: &mut A11yAnnouncer,
    ) {
        if self.account_epoch != Some(epoch) {
            if self.account_epoch.is_some() {
                announcer.clear();
            }
            self.account_epoch = Some(epoch);
            self.connection = ConnectionNotice::Unseen;
            self.frozen = BannerPresence::Absent;
            self.unconfirmed_login = BannerPresence::Absent;
        }
    }

    /// Synchronize the connection banner transition into `announcer`.
    pub(in crate::ui) fn sync_connection(
        &mut self,
        mode: PaneMode,
        indicator: Option<ConnectionIndicator>,
        announcer: &mut A11yAnnouncer,
    ) {
        if mode != PaneMode::Ready {
            self.connection = ConnectionNotice::Unseen;
            return;
        }
        match indicator {
            Some(ConnectionIndicator::Offline) => {
                if self.connection != ConnectionNotice::Offline {
                    self.connection = ConnectionNotice::Offline;
                    announcer.announce_assertive(tr(keys::Q_MISC_WAITING_FOR_NETWORK));
                }
            }
            Some(ConnectionIndicator::Transitioning(label)) => {
                if self.connection != ConnectionNotice::Banner(label) {
                    self.connection = ConnectionNotice::Banner(label);
                    announcer.announce_assertive(label);
                }
            }
            None => {
                let recovered = matches!(
                    self.connection,
                    ConnectionNotice::Offline | ConnectionNotice::Banner(_)
                );
                self.connection = ConnectionNotice::Online;
                if recovered {
                    announcer.announce_polite(tr(keys::Q_OPS_CONNECTED));
                }
            }
        }
    }

    fn sync_banner(
        slot: &mut BannerPresence,
        active: bool,
        text: impl FnOnce() -> SharedString,
        announcer: &mut A11yAnnouncer,
    ) {
        match (*slot, active) {
            (BannerPresence::Absent, true) => {
                *slot = BannerPresence::Shown;
                announcer.announce_assertive(text());
            }
            (BannerPresence::Shown, false) => {
                *slot = BannerPresence::Absent;
            }
            (BannerPresence::Absent, false) | (BannerPresence::Shown, true) => {}
        }
    }

    fn sync_disk(&mut self, disk_title: Option<&'static str>, announcer: &mut A11yAnnouncer) {
        let next = match disk_title {
            Some(title) => DiskNotice::Shown(title),
            None => DiskNotice::Absent,
        };
        if self.disk_full != next {
            self.disk_full = next;
            if let DiskNotice::Shown(title) = next {
                announcer.announce_assertive(title);
            }
        }
    }

    /// Synchronize all main-window global banner transitions into `announcer`.
    pub(in crate::ui) fn sync_all(&mut self, input: ShellLiveInput, announcer: &mut A11yAnnouncer) {
        self.sync_account_epoch(input.epoch, announcer);
        self.sync_connection(input.mode, input.connection, announcer);
        Self::sync_banner(
            &mut self.frozen,
            input.frozen,
            || tr(keys::Q_OPS_YOUR_ACCOUNT_IS_FROZEN_VIEW).into(),
            announcer,
        );
        Self::sync_banner(
            &mut self.unconfirmed_login,
            input.unconfirmed_login,
            || tr(keys::UNCONFIRMED_AUTH_TITLE).into(),
            announcer,
        );
        self.sync_disk(input.disk_title, announcer);
    }
}

impl QuillApp {
    /// Synchronize the main window's account epoch into `ShellLiveTracker`
    /// (clearing stale prior-account live-region text on switch) before
    /// `per_window_upkeep` drains the active account's window notes.
    pub(in crate::ui) fn sync_shell_live_account_epoch(&mut self) {
        self.frame
            .shell_live
            .sync_account_epoch(self.screen.epoch, &mut self.frame.announcer);
    }

    /// Drive main-window global banner live-region transitions into
    /// `self.frame.announcer`. Runs in unlocked main-window scope right before
    /// `drain_window_a11y_notes()` and `announcer.render()`.
    pub(in crate::ui) fn sync_shell_live_banners(
        &mut self,
        connection: Option<ConnectionIndicator>,
        disk_title: Option<&'static str>,
    ) {
        let input = ShellLiveInput {
            epoch: self.screen.epoch,
            mode: self.pane_mode(),
            connection,
            frozen: self
                .session()
                .is_some_and(|session| session.sync.freeze.is_some()),
            unconfirmed_login: self
                .session()
                .is_some_and(|session| !session.settings.notices.unconfirmed_entries().is_empty()),
            disk_title,
        };
        self.frame
            .shell_live
            .sync_all(input, &mut self.frame.announcer);
    }
}

#[cfg(test)]
mod unit_tests {
    use super::{ShellLiveInput, ShellLiveTracker};
    use crate::ui::a11y::A11yAnnouncer;
    use crate::ui::app::PaneMode;
    use crate::ui::on_screen::ScreenEpoch;
    use quill::lang::{keys, tr};
    use quill::state::ConnectionIndicator;

    fn frame(
        epoch: ScreenEpoch,
        mode: PaneMode,
        connection: Option<ConnectionIndicator>,
        frozen: bool,
        unconfirmed_login: bool,
        disk_title: Option<&'static str>,
    ) -> ShellLiveInput {
        ShellLiveInput {
            epoch,
            mode,
            connection,
            frozen,
            unconfirmed_login,
            disk_title,
        }
    }

    #[test]
    fn shell_live_tracker_announces_transitions_once_without_redraw_spam_or_startup_connected() {
        let mut tracker = ShellLiveTracker::default();
        let mut announcer = A11yAnnouncer::default();
        let epoch1 = ScreenEpoch::default();

        // Startup Unseen -> Ready (online) must NOT announce "Connected".
        tracker.sync_all(
            frame(epoch1, PaneMode::Ready, None, false, false, None),
            &mut announcer,
        );
        assert_eq!(announcer.polite_wire_text().as_ref(), "");
        assert_eq!(announcer.assertive_wire_text().as_ref(), "");
        let _ = announcer.render();

        // Online -> Offline announces "Waiting for network…" assertively once.
        tracker.sync_all(
            frame(
                epoch1,
                PaneMode::Ready,
                Some(ConnectionIndicator::Offline),
                false,
                false,
                None,
            ),
            &mut announcer,
        );
        let offline_text = tr(keys::Q_MISC_WAITING_FOR_NETWORK);
        assert_eq!(announcer.assertive_wire_text().as_ref(), offline_text);
        let _ = announcer.render();

        // Repeated Offline frame must NOT re-announce (no \u{200B} parity flip).
        tracker.sync_all(
            frame(
                epoch1,
                PaneMode::Ready,
                Some(ConnectionIndicator::Offline),
                false,
                false,
                None,
            ),
            &mut announcer,
        );
        assert_eq!(announcer.assertive_wire_text().as_ref(), offline_text);
        let _ = announcer.render();

        // Offline -> Transitioning announces the new label once.
        let connecting = tr(keys::Q_MISC_CONNECTION_CONNECTING);
        tracker.sync_all(
            frame(
                epoch1,
                PaneMode::Ready,
                Some(ConnectionIndicator::Transitioning(connecting)),
                false,
                false,
                None,
            ),
            &mut announcer,
        );
        assert_eq!(announcer.assertive_wire_text().as_ref(), connecting);
        let _ = announcer.render();

        // Repeated Transitioning frame is a no-op.
        tracker.sync_all(
            frame(
                epoch1,
                PaneMode::Ready,
                Some(ConnectionIndicator::Transitioning(connecting)),
                false,
                false,
                None,
            ),
            &mut announcer,
        );
        assert_eq!(announcer.assertive_wire_text().as_ref(), connecting);
        let _ = announcer.render();

        // Transitioning -> Ready announces "Connected" politely once.
        let connected = tr(keys::Q_OPS_CONNECTED);
        tracker.sync_all(
            frame(epoch1, PaneMode::Ready, None, false, false, None),
            &mut announcer,
        );
        assert_eq!(announcer.polite_wire_text().as_ref(), connected);
        let _ = announcer.render();

        // Repeated Ready frame does not flip polite parity.
        tracker.sync_all(
            frame(epoch1, PaneMode::Ready, None, false, false, None),
            &mut announcer,
        );
        assert_eq!(announcer.polite_wire_text().as_ref(), connected);
        let _ = announcer.render();

        // Non-Ready PaneMode resets silently without announcing "Connected" on return.
        tracker.sync_all(
            frame(
                epoch1,
                PaneMode::Ready,
                Some(ConnectionIndicator::Offline),
                false,
                false,
                None,
            ),
            &mut announcer,
        );
        let _ = announcer.render();
        announcer.clear();
        let _ = announcer.render();

        tracker.sync_all(
            frame(epoch1, PaneMode::Connecting, None, false, false, None),
            &mut announcer,
        );
        tracker.sync_all(
            frame(epoch1, PaneMode::Ready, None, false, false, None),
            &mut announcer,
        );
        assert_eq!(announcer.polite_wire_text().as_ref(), "");
        assert_eq!(announcer.assertive_wire_text().as_ref(), "");
        let _ = announcer.render();

        // Frozen, unconfirmed-login, and disk-full banners announce assertively once
        // on Absent -> Shown and re-arm after Absent.
        let frozen_text = tr(keys::Q_OPS_YOUR_ACCOUNT_IS_FROZEN_VIEW);
        tracker.sync_all(
            frame(epoch1, PaneMode::Ready, None, true, false, None),
            &mut announcer,
        );
        assert_eq!(announcer.assertive_wire_text().as_ref(), frozen_text);
        let _ = announcer.render();

        // Steady frame produces no repeat flip.
        tracker.sync_all(
            frame(epoch1, PaneMode::Ready, None, true, false, None),
            &mut announcer,
        );
        assert_eq!(announcer.assertive_wire_text().as_ref(), frozen_text);
        let _ = announcer.render();

        // Clear and re-appear re-arms (flips parity vs last rendered wire text).
        tracker.sync_all(
            frame(epoch1, PaneMode::Ready, None, false, false, None),
            &mut announcer,
        );
        let _ = announcer.render();
        tracker.sync_all(
            frame(epoch1, PaneMode::Ready, None, true, false, None),
            &mut announcer,
        );
        assert_eq!(
            announcer.assertive_wire_text().as_ref(),
            format!("{frozen_text}\u{200B}")
        );
        let _ = announcer.render();

        // Unconfirmed login and direct disk-full <-> unwritable transitions.
        let login_text = tr(keys::UNCONFIRMED_AUTH_TITLE);
        tracker.sync_all(
            frame(epoch1, PaneMode::Ready, None, true, true, None),
            &mut announcer,
        );
        assert_eq!(announcer.assertive_wire_text().as_ref(), login_text);
        let _ = announcer.render();

        let disk_text = tr(keys::Q_DISK_FULL_TITLE);
        let unwritable_text = tr(keys::Q_DISK_UNWRITABLE_TITLE);
        tracker.sync_all(
            frame(epoch1, PaneMode::Ready, None, true, true, Some(disk_text)),
            &mut announcer,
        );
        assert_eq!(announcer.assertive_wire_text().as_ref(), disk_text);
        let _ = announcer.render();

        // Direct "Disk is full" -> "Quill can't write its data folder" announces once.
        tracker.sync_all(
            frame(
                epoch1,
                PaneMode::Ready,
                None,
                true,
                true,
                Some(unwritable_text),
            ),
            &mut announcer,
        );
        assert_eq!(announcer.assertive_wire_text().as_ref(), unwritable_text);
        let _ = announcer.render();

        // Repeat same unwritable title must NOT spam (\u{200B} parity unchanged).
        tracker.sync_all(
            frame(
                epoch1,
                PaneMode::Ready,
                None,
                true,
                true,
                Some(unwritable_text),
            ),
            &mut announcer,
        );
        assert_eq!(announcer.assertive_wire_text().as_ref(), unwritable_text);
        let _ = announcer.render();

        // Direct transition back to "Disk is full" announces once.
        tracker.sync_all(
            frame(epoch1, PaneMode::Ready, None, true, true, Some(disk_text)),
            &mut announcer,
        );
        assert_eq!(announcer.assertive_wire_text().as_ref(), disk_text);
        let _ = announcer.render();

        // Cross-account ScreenEpoch isolation (B3 + 4B):
        // Put epoch1 offline with active assertive AND polite announcements,
        // plus frozen + unconfirmed_login + disk_full active.
        announcer.announce_polite("Account A status");
        tracker.sync_all(
            frame(
                epoch1,
                PaneMode::Ready,
                Some(ConnectionIndicator::Offline),
                true,
                true,
                Some(disk_text),
            ),
            &mut announcer,
        );
        assert_eq!(announcer.polite_wire_text().as_ref(), "Account A status");
        assert_eq!(announcer.assertive_wire_text().as_ref(), offline_text);
        let _ = announcer.render();

        // Switch to epoch2 which is Ready (online), no frozen/login, disk_full STILL active:
        // 1) Automatically clears Account A's stale polite & assertive text (no manual clear!).
        // 2) Must NOT falsely announce "Connected".
        // 3) Process-wide disk_full with unchanged title must NOT duplicate-announce.
        let epoch2 = epoch1.next();
        tracker.sync_all(
            frame(epoch2, PaneMode::Ready, None, false, false, Some(disk_text)),
            &mut announcer,
        );
        assert_eq!(announcer.polite_wire_text().as_ref(), "");
        assert_eq!(announcer.assertive_wire_text().as_ref(), "");
        let _ = announcer.render();

        // Switch to epoch3 where frozen is active: account-scoped reset MUST re-announce!
        let epoch3 = epoch2.next();
        tracker.sync_all(
            frame(epoch3, PaneMode::Ready, None, true, false, Some(disk_text)),
            &mut announcer,
        );
        assert_eq!(announcer.assertive_wire_text().as_ref(), frozen_text);
        let _ = announcer.render();

        // Switch to epoch4 where unconfirmed_login is active: MUST re-announce!
        let epoch4 = epoch3.next();
        tracker.sync_all(
            frame(epoch4, PaneMode::Ready, None, false, true, Some(disk_text)),
            &mut announcer,
        );
        assert_eq!(announcer.assertive_wire_text().as_ref(), login_text);
        let _ = announcer.render();

        // Mid-frame ordering invariant (after `flush_notifications` switches
        // accounts and before `per_window_upkeep` drains Account B /
        // switch-failure notes): `sync_account_epoch` clears the prior
        // account's stale assertive text, and a newly drained note for the new
        // epoch is preserved when `sync_all` runs later in the same frame.
        let epoch5 = epoch4.next();
        tracker.sync_account_epoch(epoch5, &mut announcer);
        assert_eq!(announcer.assertive_wire_text().as_ref(), "");
        announcer.announce_assertive("Could not switch account");
        tracker.sync_all(
            frame(epoch5, PaneMode::Ready, None, false, false, Some(disk_text)),
            &mut announcer,
        );
        assert_eq!(
            announcer.assertive_wire_text().as_ref(),
            "Could not switch account"
        );
        let _ = announcer.render();
    }
}
