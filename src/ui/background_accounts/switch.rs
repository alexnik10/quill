//! Switching accounts without restarting either client: the outgoing
//! account's client keeps running in the background and the incoming one,
//! when it already runs there, comes forward with its session as it is.

use super::*;
use crate::ui::connect_ui::{ConnectStage, live_status_for};
use crate::ui::status_note::StatusNote;

impl QuillApp {
    /// Hand the account on screen to the background instead of closing it.
    /// Its open chat is closed in TDLib and it goes offline, as tdesktop's
    /// inactive accounts are. A client in the sign-in flow, or in a call
    /// (which would go on with no window to hang it up), is closed instead.
    pub(in crate::ui) fn retire_live_to_background(&mut self, cx: &mut Context<Self>) {
        let Some(mut live) = self.take_live() else {
            return;
        };
        let key = live.driver.session.account.clone();
        let status = background_status(&live.driver.session.auth, live.started);
        let in_call = live.driver.session.calls.active_call.is_some()
            || live.driver.session.calls.active_group_call.is_some();
        self.background
            .clients_mut()
            .retain(|client| client.key != key);
        if !status.stops_client() && !in_call && !live.bridge.stopped_unexpectedly() {
            let _ = live.driver.leave_for_background();
            let _ = live.driver.set_online(false);
            live.bridge.wake_with(&quill::wake::BACKGROUND_UPDATES);
            let unread = AccountUnread::of(&live.driver.session);
            let stage = if status == BackgroundStatus::Ready {
                ClientStage::Ready(live)
            } else {
                ClientStage::Connecting(live)
            };
            self.background
                .clients_mut()
                .push(BackgroundClient { key, stage, unread });
        } else {
            self.close_live_later(live, !status.stops_client(), cx);
            if let Some(down) = Down::of(&status) {
                self.background.clients_mut().push(BackgroundClient {
                    key,
                    stage: ClientStage::Down(down),
                    unread: AccountUnread::default(),
                });
            }
        }
    }

    /// Take `key`'s background client when it runs (signed in, or still
    /// restoring its session), so the switch can bring it forward. A dead
    /// one is closed instead: two clients must never open one database.
    pub(in crate::ui) fn take_background_live(
        &mut self,
        key: &AccountKey,
        cx: &mut Context<Self>,
    ) -> Option<LiveConnect> {
        self.background.prepare.cancel(key);
        let index = self
            .background
            .clients
            .iter()
            .position(|client| &client.key == key)?;
        let client = self.background.clients_mut().remove(index);
        let key = client.key.clone();
        let live = client.into_live()?;
        if !live.bridge.stopped_unexpectedly() {
            return Some(live);
        }
        // Closed without waiting; `start_connection` opens the database
        // again only once it is (`closing::closed`).
        self.close_later(key, live, false, cx);
        None
    }

    /// Put a running client on screen: what `start_connection` does once
    /// its client exists, minus the restart. The chat list, folders and
    /// counters are there at once.
    pub(in crate::ui) fn adopt_live(&mut self, mut live: LiveConnect, cx: &mut Context<Self>) {
        self.connect.replace_client();
        self.connection.presence.reset();
        let auth = live.driver.session.auth.clone();
        self.set_note(StatusNote::silent(live_status_for(&auth)));
        self.auth_demo.stage = ConnectStage::Shown(auth);
        if live.driver.session.calls.active_call.is_some() {
            live.attach_call_engine(&DiscardSink);
        } else {
            live.defer_call_engine(Arc::new(DiscardSink));
        }
        // The auto-switch runs on screen; its settings are the app's.
        live.driver.reload_proxy_prefs();
        // So is the interface language: the pack it made in the background
        // is not installed over the one shown.
        let _ = live.driver.adopt_saved_language();
        live.driver.set_stream_volume(self.players.volume());
        live.bridge.wake_with(&quill::wake::UPDATES);
        self.put_on_screen(live);
        self.reload_account_keybindings(cx);
        self.reload_account_wallpapers(cx);
        self.spawn_poll_loop(cx);
        self.ensure_background_accounts(cx);
        cx.notify();
    }
}
