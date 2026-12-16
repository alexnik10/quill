#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::link_inbox::raise_main_window;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::*;
use gpui_kit::*;
use quill::clock::Instant;
use quill::lang::{keys, tr};
use quill::state::Session;

pub(crate) type ExitAfterStop = Box<dyn Fn(&mut Window, &mut App)>;

/// Whether a Quit is held behind the "Stop and quit?" alert. The alert's
/// Stop runs the exit; the alert closing, or the exports ending under it
/// (`quit_gate_upkeep`), lets the hold go.
#[derive(Default)]
pub(crate) enum QuitGate {
    #[default]
    Open,
    Held {
        exit: ExitAfterStop,
        /// The alert's dialog id: the hold ending closes that dialog, not
        /// whatever box opened above it since.
        alert: gpui_kit::component::dialog::DialogId,
    },
}

impl QuitGate {
    pub(crate) fn is_held(&self) -> bool {
        matches!(self, Self::Held { .. })
    }

    /// Leave the hold, giving back the exit it kept.
    fn take(&mut self) -> Option<ExitAfterStop> {
        match std::mem::take(self) {
            Self::Held { exit, .. } => Some(exit),
            Self::Open => None,
        }
    }
}

fn exporting(session: &Session) -> bool {
    let settings = &session.settings;
    let chat = settings.chat_export.as_ref();
    let account = settings.account_export.as_ref();
    chat.is_some_and(|export| !export.progress().is_settled())
        || account.is_some_and(|export| !export.progress().is_settled())
        || (settings.rich_html_exports.iter()).any(|export| export.outcome().is_none())
}

impl QuillApp {
    fn all_sessions(&self) -> impl Iterator<Item = &Session> {
        let background = self.background.clients().iter();
        self.session()
            .into_iter()
            .chain(background.filter_map(|client| client.live().map(|live| &live.driver.session)))
    }

    fn stop_exports(&self) {
        self.all_sessions()
            .flat_map(|session| session.settings.export_links())
            .for_each(|link| link.cancel());
    }

    pub(in crate::ui) fn stop_exports_and_wait(&self, until: Instant) {
        self.stop_exports();
        for link in self.all_sessions().flat_map(|s| s.settings.export_links()) {
            link.wait_ended(until);
        }
    }

    pub(in crate::ui) fn exporting_anywhere(&self) -> bool {
        self.all_sessions().any(exporting)
    }

    pub(crate) fn exit_held_by_export(
        &mut self,
        exit: impl Fn(&mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.all_sessions().any(exporting) {
            return false;
        }
        // Locked: the "Stop and quit?" box would be a box of a locked
        // window, never drawn, holding every later Quit and the OS shutdown.
        // A Quit from the lock screen quits safely instead: the exports stop
        // as that box's Stop does, and the quit's own teardown waits for
        // them to end (`close_all_for_quit`).
        if self.refused_while_locked() {
            self.stop_exports();
            return false;
        }
        raise_main_window(window, cx);
        // A second Quit under the alert keeps the alert and takes over the
        // exit it will run.
        if let QuitGate::Held { exit: kept, .. } = &mut self.main_window.quit_gate {
            *kept = Box::new(exit);
            return true;
        }
        let app = cx.entity().downgrade();
        let alert = window.open_alert_dialog(cx, move |alert, _, _| {
            let (stop, closed) = (app.clone(), app.clone());
            alert
                .description(tr(keys::EXPORT_SURE_STOP))
                .ok_text(tr(keys::EXPORT_STOP))
                .ok_variant(ButtonVariant::Danger)
                .cancel_text(tr(keys::CANCEL))
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let exit = stop.update(cx, |this, _| {
                        this.stop_exports();
                        this.main_window.quit_gate.take()
                    });
                    if let Ok(Some(exit)) = exit {
                        exit(window, cx);
                    }
                    true
                })
                .on_close(move |_, window, cx| {
                    window.set_shutdown_block_reason(None);
                    let _ =
                        closed.update(cx, |this, _| this.main_window.quit_gate = QuitGate::Open);
                })
        });
        window.set_shutdown_block_reason(Some(tr(keys::EXPORT_PROGRESS_TITLE)));
        self.main_window.quit_gate = QuitGate::Held {
            exit: Box::new(exit),
            alert,
        };
        true
    }

    /// The exports ended while the alert was up: nothing is left to stop,
    /// so the alert goes and the shutdown is no longer held. The Quit is not
    /// carried out: the user was asked about stopping, not about quitting
    /// now.
    pub(in crate::ui) fn quit_gate_upkeep(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.main_window.quit_gate.is_held() || self.exporting_anywhere() {
            return;
        }
        let QuitGate::Held { alert, .. } = std::mem::take(&mut self.main_window.quit_gate) else {
            return;
        };
        window.set_shutdown_block_reason(None);
        window.close_dialog_by_id(alert, cx);
        cx.notify();
    }

    pub(crate) fn exit_after_exports(
        &mut self,
        exit: impl Fn(&mut Window, &mut App) + Clone + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.exit_held_by_export(exit.clone(), window, cx) {
            exit(window, cx);
        }
    }
}

pub(crate) fn quit_app(window: &mut Window, cx: &mut App) {
    window.remove_window();
    cx.quit();
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "export_quit_tests.rs"]
mod tests;
