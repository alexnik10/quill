//! Connect driver: proxy settings (`parity:proxy-settings`). Every proxy
//! request may be sent before authorization (schema 1.8.67 :16202), so
//! the gate is "not shutting down", not "auth Ready".
use super::*;
use crate::ids::RequestId;
use crate::proxy::{PingStatus, ProxyDraft, ProxyEntry, RotationAction, SystemStepState};
use crate::proxy_sync::{ProxySyncStep, plan_proxy_sync};
use crate::settings::save_proxy_prefs;
use crate::state::RequestPurpose;
use crate::state::SettingsPurpose;
use crate::system_proxy::{Detected, SYSTEM_PROXY_COMMENT, SystemProxyStep, plan_system_proxy};
use crate::telegram::envelope::ConnectionState;
use crate::telegram::requests::{
    add_proxy, disable_proxy, edit_proxy, enable_proxy, get_proxies, ping_proxy, remove_proxy,
    set_prefer_ipv6,
};

impl<S: JsonSender> ConnectDriver<S> {
    fn proxy_path_active(&self) -> bool {
        self.session.shutdown.is_running()
    }

    /// `getProxies` — once per session when nothing is cached (the
    /// connection strip needs to know whether a proxy is enabled), and
    /// again whenever a mutation marked the list stale.
    pub fn maybe_fetch_proxies(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        self.maybe_fetch_proxies_at(crate::clock::Instant::now())
    }

    fn maybe_fetch_proxies_at(
        &mut self,
        now: crate::clock::Instant,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.proxy_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let proxy = &self.session.settings.proxy;
        if !proxy.ops.wanted(now) {
            return Ok(None);
        }
        // Background refetch: the box's error line is the user's, and a
        // list refresh the driver asked for does not wipe it.
        self.send_get_proxies_at(now).map(Some)
    }

    /// Explicit refresh (the dialog's open / Refresh).
    pub fn fetch_proxies(&mut self) -> Result<RequestId, ConnectSendError> {
        self.session.settings.proxy.error = None;
        // A fetch already out is the one to wait for, not a second one.
        if let Some(out) = self.session.settings.proxy.ops.fetch_out() {
            return Ok(out);
        }
        self.send_get_proxies_at(crate::clock::Instant::now())
    }

    fn send_get_proxies_at(
        &mut self,
        now: crate::clock::Instant,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.proxy_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self.session.request(RequestPurpose::GetProxies, None);
        match self.sender.send_json(&get_proxies(extra)) {
            Ok(()) => {
                self.session.settings.proxy.ops.fetch_sent(extra);
                Ok(extra)
            }
            Err(err) => {
                self.session.requests.take(extra);
                // Asked again by `ingest` once the retry wait is over.
                self.session.settings.proxy.ops.fetch_unsent(now);
                Err(err)
            }
        }
    }

    /// Refetch after a mutation marked the list stale (called from
    /// `ingest`, the `refresh_*_if_stale` pattern).
    pub fn refresh_proxies_if_stale(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        self.refresh_proxies_if_stale_at(crate::clock::Instant::now())
    }

    pub(crate) fn refresh_proxies_if_stale_at(
        &mut self,
        now: crate::clock::Instant,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        // `parity:data-proxy-web`: carriers TDLib opened or closed.
        self.run_carrier_work();
        if !self.session.settings.proxy.ops.refetch_due(now) {
            return Ok(None);
        }
        self.maybe_fetch_proxies_at(now)
    }

    /// `by` is the system step this mutation carries out; `None` is the
    /// user's own change (the proxy box, a rotation, a mirror of the
    /// account on screen). A system step's stage is the session's
    /// `system_step`; a user change leaves it and the other side's error
    /// alone.
    fn send_proxy_mutation(
        &mut self,
        by: Option<&SystemProxyStep>,
        build: impl FnOnce(RequestId) -> String,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.proxy_path_active() || self.session.settings.proxy.ops.changing() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self.session.request(RequestPurpose::MutateProxy, None);
        match self.sender.send_json(&build(extra)) {
            Ok(()) => {
                let proxy = &mut self.session.settings.proxy;
                proxy.ops.change_sent(extra);
                match by {
                    None => proxy.error = None,
                    Some(step) => {
                        proxy.system_step = SystemStepState::InFlight {
                            step: step.clone(),
                            at: crate::clock::Instant::now(),
                            request: extra,
                        }
                    }
                }
                Ok(extra)
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// `addProxy`; `enable` switches to it at once. The draft must have
    /// passed `ProxyDraft::validated`.
    pub fn add_proxy(
        &mut self,
        draft: &ProxyDraft,
        enable: bool,
        comment: &str,
    ) -> Result<RequestId, ConnectSendError> {
        self.add_proxy_by(None, draft, enable, comment)
    }

    fn add_proxy_by(
        &mut self,
        by: Option<&SystemProxyStep>,
        draft: &ProxyDraft,
        enable: bool,
        comment: &str,
    ) -> Result<RequestId, ConnectSendError> {
        // Without a carrier host a web proxy is saved, never switched to:
        // switching would cut the connection (`crate::proxy_carrier`).
        let enable = enable && self.session.settings.proxy.can_enable(draft.kind);
        self.send_proxy_mutation(by, |extra| add_proxy(extra, draft, enable, comment))
    }

    /// `editProxy` of an existing entry.
    pub fn edit_proxy(
        &mut self,
        proxy_id: i32,
        draft: &ProxyDraft,
        enable: bool,
        comment: &str,
    ) -> Result<RequestId, ConnectSendError> {
        self.edit_proxy_by(None, proxy_id, draft, enable, comment)
    }

    fn edit_proxy_by(
        &mut self,
        by: Option<&SystemProxyStep>,
        proxy_id: i32,
        draft: &ProxyDraft,
        enable: bool,
        comment: &str,
    ) -> Result<RequestId, ConnectSendError> {
        if self.session.settings.proxy.find(proxy_id).is_none() {
            return Err(ConnectSendError::InvalidRequest);
        }
        // TDLib turns the edited proxy back on when it is the active one
        // (`ConnectionCreator::add_proxy`), which would leave the user
        // offline behind a web proxy no host can carry: refuse it.
        let proxy = &self.session.settings.proxy;
        let edits_enabled = proxy.find(proxy_id).is_some_and(|p| p.is_enabled);
        if !proxy.can_enable(draft.kind) && edits_enabled {
            return Err(ConnectSendError::InvalidRequest);
        }
        let enable = enable && proxy.can_enable(draft.kind);
        let sent = self.send_proxy_mutation(by, |extra| {
            edit_proxy(extra, proxy_id, draft, enable, comment)
        });
        // The old result is dropped only once the edit is on its way.
        if sent.is_ok() {
            self.session.settings.proxy.pings.remove(&proxy_id);
        }
        sent
    }

    /// `enableProxy` (TDLib keeps one enabled at a time).
    pub fn enable_proxy(&mut self, proxy_id: i32) -> Result<RequestId, ConnectSendError> {
        self.enable_proxy_by(None, proxy_id)
    }

    fn enable_proxy_by(
        &mut self,
        by: Option<&SystemProxyStep>,
        proxy_id: i32,
    ) -> Result<RequestId, ConnectSendError> {
        let proxy = &self.session.settings.proxy;
        let enableable = proxy
            .find(proxy_id)
            .is_some_and(|p| proxy.can_enable(p.proxy.kind));
        if !enableable {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.send_proxy_mutation(by, |extra| enable_proxy(extra, proxy_id))
    }

    /// `disableProxy` — back to a direct connection.
    pub fn disable_proxy(&mut self) -> Result<RequestId, ConnectSendError> {
        self.send_proxy_mutation(None, disable_proxy)
    }

    pub fn remove_proxy(&mut self, proxy_id: i32) -> Result<RequestId, ConnectSendError> {
        self.remove_proxy_by(None, proxy_id)
    }

    fn remove_proxy_by(
        &mut self,
        by: Option<&SystemProxyStep>,
        proxy_id: i32,
    ) -> Result<RequestId, ConnectSendError> {
        if self.session.settings.proxy.find(proxy_id).is_none() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let sent = self.send_proxy_mutation(by, |extra| remove_proxy(extra, proxy_id));
        if sent.is_ok() {
            self.session.settings.proxy.pings.remove(&proxy_id);
        }
        sent
    }

    /// `pingProxy` for a list entry.
    pub fn ping_listed_proxy(&mut self, proxy_id: i32) -> Result<RequestId, ConnectSendError> {
        let draft = self
            .session
            .settings
            .proxy
            .find(proxy_id)
            .map(|p| p.proxy.clone())
            .ok_or(ConnectSendError::InvalidRequest)?;
        self.ping_draft(proxy_id, &draft)
    }

    /// `pingProxy` for the open link-confirmation box's proxy (not in the
    /// list); the box's stage becomes `Checking` with this request.
    pub fn ping_link_proxy(&mut self) -> Result<RequestId, ConnectSendError> {
        let Some(draft) = self.session.settings.proxy.link.draft().cloned() else {
            return Err(ConnectSendError::InvalidRequest);
        };
        if !self.proxy_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self.session.request(
            RequestPurpose::Settings(SettingsPurpose::PingLinkProxy),
            None,
        );
        match self.sender.send_json(&ping_proxy(extra, &draft)) {
            Ok(()) => {
                self.session.settings.proxy.link_checking(extra);
                Ok(extra)
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    fn ping_draft(&mut self, slot: i32, draft: &ProxyDraft) -> Result<RequestId, ConnectSendError> {
        if !self.proxy_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self.session.request(
            RequestPurpose::Settings(SettingsPurpose::PingProxy { proxy_id: slot }),
            None,
        );
        match self.sender.send_json(&ping_proxy(extra, draft)) {
            Ok(()) => {
                // Only this request's answer settles the slot: a newer ping
                // or an edit that replaces it leaves this one's answer
                // matching nothing.
                self.session
                    .settings
                    .proxy
                    .pings
                    .insert(slot, PingStatus::Checking(extra));
                Ok(extra)
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// `setOption("prefer_ipv6")`.
    pub fn set_prefer_ipv6(&mut self, on: bool) -> Result<RequestId, ConnectSendError> {
        if !self.proxy_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self.session.request(
            RequestPurpose::Settings(SettingsPurpose::SetPreferIpv6 { on }),
            None,
        );
        self.session.settings.proxy.error = None;
        match self.sender.send_json(&set_prefer_ipv6(extra, on)) {
            Ok(()) => {
                self.session.settings.proxy.ops.ipv6_sent(on, extra);
                Ok(extra)
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// Persist the auto-switch preferences (`proxy_prefs.json`).
    pub fn save_proxy_prefs(&mut self) -> std::io::Result<()> {
        save_proxy_prefs(&self.paths, &self.session.settings.proxy.prefs)
    }

    /// Re-read the app-wide auto-switch settings: another account may have
    /// changed them while this one was in the background.
    pub fn reload_proxy_prefs(&mut self) {
        self.session.settings.proxy.prefs = crate::settings::load_proxy_prefs(&self.paths);
    }

    /// A background account's proxy work (`crate::proxy_sync`): its first
    /// `getProxies`, then one step toward the app's list (`target`, the
    /// list of the account on screen) and IPv6 choice. Each change marks
    /// the list stale and `ingest` refetches it, so the next call plans on
    /// the fresh list. No auto-switch here: the account on screen runs it
    /// and its pick is mirrored. Returns whether a request went out.
    pub fn sync_proxies_to(&mut self, target: &[ProxyEntry], prefer_ipv6: bool) -> bool {
        if !self.proxy_path_active() {
            return false;
        }
        if self.maybe_fetch_proxies().ok().flatten().is_some() {
            return true;
        }
        let proxy = &self.session.settings.proxy;
        if proxy.busy() {
            return false;
        }
        let Some(current) = proxy.all_entries() else {
            return false;
        };
        let step = plan_proxy_sync(target, &current).into_iter().next();
        let ipv6_differs = proxy.prefer_ipv6 != prefer_ipv6 && !proxy.ops.ipv6_setting(prefer_ipv6);
        let mut sent = ipv6_differs && self.set_prefer_ipv6(prefer_ipv6).is_ok();
        sent |= match step {
            None => false,
            Some(ProxySyncStep::Add {
                proxy,
                comment,
                enable,
            }) => self.add_proxy(&proxy, enable, &comment).is_ok(),
            Some(ProxySyncStep::Remove { id }) => self.remove_proxy(id).is_ok(),
            Some(ProxySyncStep::Enable { id }) => self.enable_proxy(id).is_ok(),
            Some(ProxySyncStep::Disable) => self.disable_proxy().is_ok(),
        };
        sent
    }

    /// "Use system proxy settings" (`crate::system_proxy`): one step that
    /// brings TDLib's list in line with the mode and what the OS reports
    /// (`detected`, read off the UI thread). For the account on screen;
    /// background accounts mirror its list. Returns whether a request
    /// went out.
    pub fn system_proxy_tick(&mut self, detected: &Detected) -> bool {
        if !self.proxy_path_active() {
            return false;
        }
        let proxy = &self.session.settings.proxy;
        if proxy.list.is_none() || proxy.busy() {
            return false;
        }
        let step = plan_system_proxy(
            proxy.prefs.use_system,
            proxy.enabled().is_some(),
            detected,
            &proxy.system,
        );
        // The last step finished (nothing is mutating); its own answer,
        // matched by request id, moved `system_step` to Accepted or
        // Refused. A refused step waits `RETRY` before it is sent again.
        let Some(step) = step else {
            self.session.settings.proxy.system_step = SystemStepState::Idle;
            return false;
        };
        let now = crate::clock::Instant::now();
        if let SystemStepState::Refused { step: last, at } =
            &self.session.settings.proxy.system_step
            && *last == step
            && now.saturating_duration_since(*at) < crate::system_proxy::RETRY
        {
            return false;
        }
        let by = Some(&step);
        let sent = match &step {
            SystemProxyStep::Add(draft) => self.add_proxy_by(by, draft, true, SYSTEM_PROXY_COMMENT),
            SystemProxyStep::Edit { id, proxy } => {
                self.edit_proxy_by(by, *id, proxy, true, SYSTEM_PROXY_COMMENT)
            }
            SystemProxyStep::Enable { id } => self.enable_proxy_by(by, *id),
            SystemProxyStep::Remove { id } => self.remove_proxy_by(by, *id),
        };
        // A step that never left is as good as a refused one: it waits
        // `RETRY` instead of going out again on every tick.
        if sent.is_err() {
            self.session.settings.proxy.system_step = SystemStepState::Refused { step, at: now };
        }
        sent.is_ok()
    }

    /// Pick a proxy mode in the proxy box. "Disable proxy" and "Use system
    /// proxy settings" turn a custom proxy off (TDLib then connects
    /// directly until [`Self::system_proxy_tick`] enables the system
    /// one); "Use custom proxy" is the caller's (it enables a list entry).
    pub fn set_proxy_mode(&mut self, use_system: bool) -> Result<(), ConnectSendError> {
        self.session.settings.proxy.prefs.use_system = use_system;
        let _ = self.save_proxy_prefs();
        let proxy = &self.session.settings.proxy;
        let anything_on =
            proxy.enabled().is_some() || (!use_system && proxy.system.iter().any(|p| p.is_enabled));
        if anything_on {
            self.disable_proxy()?;
        }
        Ok(())
    }

    /// Per-poll proxy work: the first `getProxies`, then the auto-switch
    /// machine (tdesktop `ProxyRotationManager`). Returns whether the
    /// state changed in a way the UI should redraw for.
    pub fn proxy_tick(&mut self, now_ms: u64) -> bool {
        if !self.proxy_path_active() {
            return false;
        }
        let mut changed = self.maybe_fetch_proxies().ok().flatten().is_some();
        let connected = matches!(
            self.session.connection,
            ConnectionState::Ready | ConnectionState::Updating
        );
        match self.session.settings.proxy.rotation_step(now_ms, connected) {
            RotationAction::None => {}
            RotationAction::Ping(id) => {
                if let Ok(request) = self.ping_listed_proxy(id) {
                    self.session.settings.proxy.probe_sent(id, request, now_ms);
                    changed = true;
                } else {
                    // The probe never left: it counts as failed, so the
                    // rotation moves on instead of asking again every tick.
                    self.session
                        .settings
                        .proxy
                        .pings
                        .insert(id, PingStatus::Unavailable);
                }
            }
            RotationAction::Switch(id) => {
                changed |= self.enable_proxy(id).is_ok();
            }
        }
        changed
    }
}
