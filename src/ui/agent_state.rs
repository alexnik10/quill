//! Agent access in the UI: which account Settings edits, the pending
//! "all chats" consent, and the task that re-renders when grants, requests
//! or the switch change (`docs/decisions/agent-access.md`). Grants and
//! requests live in `quill::agent`; the UI reads them on every render and
//! caches nothing.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use gpui_kit::*;
use quill::agent::activity;
use quill::agent::grants::{self, AccountGrants, ChatGrant, Scope};
use quill::agent::prompts::{self, Ask, Prompt};
use quill::ids::AccountKey;
use quill::lang::{keys, tr_with};
use std::time::Duration;

/// "All other chats" waiting for the user to say yes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct AllChatsConsent {
    pub(super) account: AccountKey,
    pub(super) scope: Scope,
}

/// The question Settings > Agent access has open, if any. One value, so a
/// close or an access-off replaces it whole.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) enum AgentBox {
    #[default]
    None,
    /// "All other chats" waiting for the user to say yes.
    Consent(AllChatsConsent),
    /// "Reset the agent token?".
    ResetToken,
}

/// What a grant row changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GrantTarget {
    Saved,
    Bots,
    OwnChannels,
    AllChats,
    Chat(i64),
}

/// The Agent access UI of the account on screen: the account Settings
/// edits, the pending consent and the page. A field of `OnScreen`.
pub(crate) struct AgentUi {
    /// The account Settings edits; `None` follows the active account.
    pub(super) picked: Option<AccountKey>,
    /// The consent or token-reset question that is open.
    pub(super) shown: AgentBox,
    /// The Agent access page's scroll, focus chat, filters and picker.
    pub(super) page: super::settings_window::AgentPageUi,
}

impl AgentUi {
    pub(super) fn consent(&self) -> Option<&AllChatsConsent> {
        match &self.shown {
            AgentBox::Consent(consent) => Some(consent),
            AgentBox::None | AgentBox::ResetToken => None,
        }
    }

    /// Ends the consent question and hands back what it asked. Any other
    /// open question stays.
    pub(super) fn take_consent(&mut self) -> Option<AllChatsConsent> {
        match std::mem::take(&mut self.shown) {
            AgentBox::Consent(consent) => Some(consent),
            other => {
                self.shown = other;
                None
            }
        }
    }

    pub(super) fn reset_open(&self) -> bool {
        self.shown == AgentBox::ResetToken
    }

    /// Ends the token-reset question; a consent opened since stays.
    pub(super) fn close_reset(&mut self) {
        if self.reset_open() {
            self.shown = AgentBox::None;
        }
    }

    /// Settings now edits `account` (`None` follows the active one). The
    /// activity filter names the old account's agents, chats and tools, so
    /// another account starts unfiltered.
    pub(super) fn pick_account(&mut self, account: Option<AccountKey>) {
        if self.picked != account {
            self.picked = account;
            self.page.reset_activity();
        }
    }

    pub(super) fn new() -> Self {
        Self {
            picked: None,
            shown: AgentBox::None,
            page: super::settings_window::AgentPageUi::new(),
        }
    }
}

/// A consent box holds the old account's key; nothing to say.
impl super::on_screen::Farewell for AgentUi {}

/// Activity rows shown at first, and added by each "Show more".
pub(super) const ACTIVITY_PAGE: usize = 50;

/// Where the UI driver's input stands. Input commands run one at a time: a
/// click of one agent landing between the characters another types would
/// leave both answers wrong, and the app-wide refusal and send slots would
/// be credited to the wrong command. A command that arrives while one runs
/// waits here, in order, and starts when the running one answers (or when
/// its task ends any other way: the next one then re-checks every switch).
pub(crate) enum Driver {
    Idle,
    /// The input command with this request id runs, as `task`: dropping the
    /// stage cancels it. A task that ends without reaching its finish
    /// (the window closed under it) leaves through
    /// `QuillApp::agent_command_abandoned`.
    Running {
        id: u64,
        _task: gpui_kit::Task<()>,
        waiting: std::collections::VecDeque<quill::agent::ui_driver::bridge::Pending>,
        /// A send the composer handed to the agent path while this command
        /// injected input (`agent_driver_send`), until the command's task
        /// takes it. It carries the screen it was built on: the command
        /// takes it only while that screen is still its own (07-026). The
        /// next command's stage starts with none.
        sent: Option<HeldSend>,
    },
}

/// A send built under the driver, with the screen it was built on. Boxed:
/// `QuillApp` is held by value on the main thread's stack.
pub(super) type HeldSend = Box<(
    super::on_screen::ScreenEpoch,
    quill::agent::ui_driver::bridge::UiSend,
)>;

/// The app's side of agent access: the task that wakes the UI for agent
/// state and requests (agents drive whichever account is on screen), a
/// send handed to the agent path, and the input commands in line. A
/// `QuillApp` field (`agent_bridge`).
pub(crate) struct AgentBridge {
    /// The input command that runs, and those waiting behind it.
    pub(super) driver: Driver,
    /// The read commands (a tree, a screenshot) in flight.
    pub(super) reads: Reads,
    /// The task that wakes the UI for agent state; dropping the bridge
    /// (the app going away) ends it.
    _wake: gpui_kit::Task<()>,
}

/// The read commands in flight, each under its request id. A read holds no
/// stage of its own, so its task lives here until it has answered (or the
/// app goes away and drops them with their agents' tool calls).
#[derive(Default)]
pub(crate) struct Reads(std::collections::HashMap<u64, gpui_kit::Task<()>>);

impl Reads {
    /// The read `id` runs as `task`.
    pub(super) fn hold(&mut self, id: u64, task: gpui_kit::Task<()>) {
        self.0.insert(id, task);
    }

    /// The read `id` answered: its task goes.
    pub(super) fn answered(&mut self, id: u64) {
        self.0.remove(&id);
    }

    /// The reads in flight.
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }
}

impl AgentBridge {
    /// The composer handed a send to the agent path: it waits in the
    /// command that is running, and only there. `false` when no command
    /// runs (nothing could take it).
    pub(super) fn hand_over_send(&mut self, send: HeldSend) -> bool {
        match &mut self.driver {
            Driver::Running { sent, .. } => {
                *sent = Some(send);
                true
            }
            Driver::Idle => false,
        }
    }

    /// The running command takes the send handed over since it last looked.
    pub(super) fn take_send(&mut self) -> Option<HeldSend> {
        match &mut self.driver {
            Driver::Running { sent, .. } => sent.take(),
            Driver::Idle => None,
        }
    }

    /// Starts the task that wakes the UI when agent state changes and
    /// raises the window for a new request.
    pub(super) fn new(window: &mut Window, cx: &mut Context<QuillApp>) -> Self {
        // screen-scope: the task wakes the UI for agent requests, and agents drive whichever account is on screen.
        let wake = QuillApp::spawn_app_in(window, cx, async move |app, cx| {
            let mut announced = 0u64;
            let mut seen = quill::wake::AGENT.epoch();
            // Shorter while the UI driver forces the element tree, so it
            // is released once the agent stops driving.
            let mut timeout = Duration::from_secs(300);
            loop {
                super::wake_wait::sleep_or_wake(
                    cx.background_executor(),
                    &quill::wake::AGENT,
                    seen,
                    timeout,
                )
                .await;
                // Woken by a change, or only by the driver's timer?
                let woke = quill::wake::AGENT.epoch() != seen;
                seen = quill::wake::AGENT.epoch();
                let alive = app
                    .update_in(cx, |app, window, cx| {
                        // The user is usually in another app: a request
                        // they have not seen yet brings Quill forward.
                        let fresh = prompts::current_for(&active_account())
                            .filter(|_| sees_agents())
                            .map(|prompt| prompt.id)
                            .filter(|id| *id != announced);
                        if let Some(id) = fresh {
                            announced = id;
                            super::link_inbox::raise_main_window(window, cx);
                        }
                        timeout = if app.agent_driver_tick(window, cx) {
                            super::agent_driver::FORCED_WAKE
                        } else {
                            Duration::from_secs(300)
                        };
                        // The forced tick alone changes nothing to draw.
                        if woke || fresh.is_some() {
                            cx.notify();
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        });
        Self {
            driver: Driver::Idle,
            reads: Reads::default(),
            _wake: wake,
        }
    }
}

impl QuillApp {
    /// Whether `chat_id` may open now: always for the user, and for an
    /// agent driving the window only when the chat is granted. A refusal
    /// is recorded for the agent's reply.
    pub(super) fn agent_may_open(&self, chat_id: quill::ids::ChatId) -> bool {
        use quill::agent::ui_driver::{guard, surface};
        if !guard::injecting() || self.driver_may_open_chat(chat_id.0) {
            return true;
        }
        guard::refuse(surface::ungranted_chat(chat_id.0));
        false
    }
}

/// The account agents act on.
pub(super) fn active_account() -> AccountKey {
    grants::open_account()
}

/// Whether TDLib's chat id layout puts `chat_id` in the secret chats' range.
pub(super) fn is_secret_chat_id(chat_id: i64) -> bool {
    quill::agent::grants::is_secret_chat_id(chat_id)
}

/// Moving to `next` gives agents more than `current` does.
pub(super) fn widens(current: Option<Scope>, next: Option<Scope>) -> bool {
    next > current
}

/// Set one grant row.
pub(super) fn apply_scope(grants: &mut AccountGrants, target: GrantTarget, scope: Option<Scope>) {
    match target {
        GrantTarget::Saved => grants.saved = scope,
        GrantTarget::Bots => grants.bots = scope,
        GrantTarget::OwnChannels => grants.own_channels = scope,
        GrantTarget::AllChats => grants.all_chats = scope,
        GrantTarget::Chat(id) => {
            if let Some(grant) = grants.chats.get_mut(&id) {
                grant.scope = scope;
            }
        }
    }
}

/// Apply what the user allowed in a request.
pub(super) fn apply_ask(grants: &mut AccountGrants, ask: &Ask) {
    match ask {
        Ask::Chat {
            chat_id,
            title,
            scope,
            ..
        } => {
            grants.chats.insert(
                *chat_id,
                ChatGrant {
                    scope: Some(*scope),
                    title: title.clone(),
                },
            );
        }
        Ask::AllChats { scope } => grants.all_chats = Some(*scope),
        Ask::Contacts => grants.contacts = true,
        // A confirmation changes no grant: it covers this one write.
        Ask::Write { .. } | Ask::Raw { .. } => {}
    }
}

/// The scope a grant row sets (the page reads it from the access summary).
fn scope_of(grants: &AccountGrants, target: GrantTarget) -> Option<Scope> {
    match target {
        GrantTarget::Saved => grants.saved,
        GrantTarget::Bots => grants.bots,
        GrantTarget::OwnChannels => grants.own_channels,
        GrantTarget::AllChats => grants.all_chats,
        GrantTarget::Chat(id) => grants.chats.get(&id).and_then(|grant| grant.scope),
    }
}

impl QuillApp {
    /// The account Settings edits: the picked one while it is still signed
    /// in, else the active one.
    pub(super) fn agent_settings_account(&self) -> AccountKey {
        let accounts = self.agent_account_list();
        self.agent_ui
            .picked
            .clone()
            .filter(|picked| accounts.iter().any(|record| &record.key == picked))
            .unwrap_or_else(active_account)
    }

    /// Whether Settings edits the account Quill has open. Undo, Open and
    /// Add a chat act through the open session, so they show only then;
    /// another account's grants and log are shown but not acted on.
    pub(super) fn agent_settings_on_open_account(&self) -> bool {
        self.agent_settings_account() == active_account()
    }

    /// The signed-in accounts, in the registry's order.
    pub(super) fn agent_account_list(&self) -> Vec<quill::settings::AccountRecord> {
        quill::settings::safe_app_root()
            .map(|root| quill::settings::list_accounts(&root))
            .unwrap_or_default()
    }

    /// The request the dialog shows: the oldest one for the active account.
    pub(super) fn agent_request(&self) -> Option<Prompt> {
        if !sees_agents() {
            return None;
        }
        prompts::current_for(&active_account())
    }

    /// The user picked `scope` for a row. "All other chats" asks first when
    /// the change gives agents more than they have.
    pub(super) fn choose_agent_scope(
        &mut self,
        target: GrantTarget,
        scope: Option<Scope>,
        cx: &mut Context<Self>,
    ) {
        let account = self.agent_settings_account();
        if target == GrantTarget::AllChats
            && let Some(next) = scope
            && widens(grants::for_account(&account).all_chats, scope)
        {
            self.agent_ui.shown = AgentBox::Consent(AllChatsConsent {
                account,
                scope: next,
            });
            self.open_box(crate::ui::shell::DialogKind::AgentConsent);
        } else {
            let current = scope_of(&grants::for_account(&account), target);
            let narrows = !widens(current, scope);
            self.update_grants_as(&account, narrows, |g| apply_scope(g, target, scope));
        }
        cx.notify();
    }

    /// The user said yes in the consent dialog.
    pub(super) fn confirm_all_chats(&mut self, cx: &mut Context<Self>) {
        if quill::agent::ui_driver::guard::refuse_if_injecting("allow agents in all chats") {
            return;
        }
        if let Some(consent) = self.agent_ui.take_consent() {
            self.update_grants(&consent.account, |g| g.all_chats = Some(consent.scope));
        }
        note_prompt_answered();
        cx.notify();
    }

    pub(super) fn cancel_all_chats(&mut self, cx: &mut Context<Self>) {
        self.agent_ui.take_consent();
        note_prompt_answered();
        cx.notify();
    }

    pub(super) fn set_agent_contacts(&mut self, on: bool, cx: &mut Context<Self>) {
        let account = self.agent_settings_account();
        self.update_grants_as(&account, !on, |g| g.contacts = on);
        cx.notify();
    }

    pub(super) fn remove_agent_chat(&mut self, chat_id: i64, cx: &mut Context<Self>) {
        let account = self.agent_settings_account();
        self.update_grants_as(&account, true, |g| {
            g.chats.remove(&chat_id);
        });
        cx.notify();
    }

    /// Changes `account`'s grants. A grants file that cannot be written
    /// leaves the grants as they were and says so, so the page never shows
    /// a change a restart would undo. Whether the change was kept.
    pub(super) fn update_grants(
        &mut self,
        account: &AccountKey,
        change: impl FnOnce(&mut AccountGrants),
    ) -> bool {
        self.update_grants_as(account, false, change)
    }

    /// [`Self::update_grants`] for a change that `narrows` access: it holds
    /// in memory even when the save fails (the note still says so).
    pub(super) fn update_grants_as(
        &mut self,
        account: &AccountKey,
        narrows: bool,
        change: impl FnOnce(&mut AccountGrants),
    ) -> bool {
        let result = if narrows {
            grants::update_narrowing(account, change)
        } else {
            grants::update(account, change)
        };
        match result {
            Ok(()) => true,
            Err(err) => {
                self.set_note(super::status_note::StatusNote::error(tr_with(
                    keys::Q_AGENT_GRANTS_SAVE_FAILED,
                    &[("err", &err.0)],
                )));
                narrows
            }
        }
    }

    /// Answer the request `prompt`: on Allow the grant is applied first, so
    /// the agent's next call already sees it. Nothing happens when the
    /// request is no longer the one waiting (the agent gave up).
    pub(super) fn answer_agent_request(
        &mut self,
        prompt: &Prompt,
        allow: bool,
        cx: &mut Context<Self>,
    ) {
        let waiting =
            prompts::current_for(&prompt.account).is_some_and(|current| current.id == prompt.id);
        let saved = !(waiting && allow)
            || self.update_grants(&prompt.account, |g| apply_ask(g, &prompt.ask));
        let decision = if waiting && allow && saved {
            prompts::Decision::Allowed
        } else {
            prompts::Decision::Denied
        };
        prompts::answer(prompt.id, decision);
        note_prompt_answered();
        cx.notify();
    }
}

/// The user answered one of the agent's prompts: the pointer leaving the
/// button does not pause an agent that is driving (`takeover::answered`).
fn note_prompt_answered() {
    if !quill::agent::ui_driver::guard::injecting() {
        quill::agent::ui_driver::takeover::note_answered();
    }
}

/// The grants, prompts and switch are process-wide: UI tests that touch
/// them take this lock and reset them.
#[cfg(test)]
#[cfg(feature = "demo-capture")]
pub(super) static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

// The prompt and command queues are process-wide and UI tests run in
// parallel, one thread each: only a test that set agent state up sees the
// prompts or takes the commands.
#[cfg(test)]
thread_local! {
    static SEES_PROMPTS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(super) fn sees_prompts() -> bool {
    SEES_PROMPTS.with(std::cell::Cell::get)
}

#[cfg(not(test))]
pub(super) fn sees_prompts() -> bool {
    true
}

/// Whether this window shows anything about agents: only while Agent
/// access is on. Off, every agent surface (menu entries, the connected
/// strip, requests, consents, the takeover) is gone, read here on each
/// render. UI tests that did not set agent state up never see it.
pub(super) fn sees_agents() -> bool {
    quill::agent::access::enabled() && sees_prompts()
}

/// The agents connected now.
pub(super) fn visible_connected() -> Vec<activity::Connected> {
    if sees_agents() {
        activity::connected()
    } else {
        Vec::new()
    }
}

/// What agents did for `account`, newest first.
pub(super) fn visible_activity(account: &AccountKey) -> Vec<activity::Action> {
    if sees_prompts() {
        activity::recent(account)
    } else {
        Vec::new()
    }
}

/// What agents can reach for `account`, as the Agent access page shows it.
pub(super) fn visible_summary(account: &AccountKey) -> quill::agent::summary::AccessSummary {
    let mut inputs = quill::agent::summary::live_inputs(account);
    if !sees_prompts() {
        inputs.connected.clear();
        inputs.refused.clear();
        inputs.log.clear();
    }
    quill::agent::summary::summarize(&inputs)
}

/// This thread's test set no agent state up, whatever ran on it before.
#[cfg(test)]
#[cfg(feature = "demo-capture")]
pub(super) fn forget_setup_for_test() {
    SEES_PROMPTS.with(|sees| sees.set(false));
}

/// Back to a known state: access on, confirmation off, default grants, no
/// waiting requests, an empty activity log.
#[cfg(test)]
#[cfg(feature = "demo-capture")]
pub(super) fn reset_for_test(account: &AccountKey) {
    SEES_PROMPTS.with(|sees| sees.set(true));
    quill::fast_buttons::set_persistence(false);
    prompts::deny_all();
    activity::clear();
    quill::agent::access::set_confirm_sends(false);
    quill::agent::access::set_raw_calls(true);
    let _ = grants::update(account, |g| *g = AccountGrants::default());
    quill::agent::access::set_enabled(true);
}

#[cfg(test)]
mod tests {
    use super::{GrantTarget, apply_ask, apply_scope, is_secret_chat_id, scope_of, widens};
    use quill::agent::grants::{AccountGrants, ChatGrant, Scope};
    use quill::agent::prompts::Ask;

    #[test]
    fn only_a_wider_scope_needs_consent() {
        assert!(widens(None, Some(Scope::Read)));
        assert!(widens(Some(Scope::Read), Some(Scope::ReadWrite)));
        assert!(!widens(Some(Scope::ReadWrite), Some(Scope::Read)));
        assert!(!widens(Some(Scope::Read), None));
        assert!(!widens(None, None));
    }

    #[test]
    fn secret_chat_ids_follow_tdlibs_layout() {
        assert!(is_secret_chat_id(-2_000_000_000_001));
        assert!(is_secret_chat_id(-1_998_000_000_000));
        assert!(!is_secret_chat_id(-1_001_234_567_890));
        assert!(!is_secret_chat_id(123_456_789));
    }

    #[test]
    fn rows_and_requests_edit_the_grants() {
        let mut grants = AccountGrants::default();
        apply_scope(&mut grants, GrantTarget::Saved, None);
        assert_eq!(scope_of(&grants, GrantTarget::Saved), None);
        apply_scope(&mut grants, GrantTarget::AllChats, Some(Scope::Read));
        assert_eq!(grants.all_chats, Some(Scope::Read));

        apply_ask(
            &mut grants,
            &Ask::Chat {
                chat_id: 7,
                title: "Ann".into(),
                secret: false,
                scope: Scope::Read,
            },
        );
        assert_eq!(scope_of(&grants, GrantTarget::Chat(7)), Some(Scope::Read));
        apply_scope(&mut grants, GrantTarget::Chat(7), None);
        assert_eq!(
            grants.chats.get(&7),
            Some(&ChatGrant {
                scope: None,
                title: "Ann".into()
            }),
            "Off keeps the entry so the chat stays blocked"
        );
        apply_ask(&mut grants, &Ask::Contacts);
        assert!(grants.contacts);
        apply_ask(
            &mut grants,
            &Ask::AllChats {
                scope: Scope::ReadWrite,
            },
        );
        assert_eq!(grants.all_chats, Some(Scope::ReadWrite));
    }
}
