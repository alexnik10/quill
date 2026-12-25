//! Slice parity:auth-multi-account (UI half): the Accounts dialog — list
//! accounts, switch between them, add a new one, remove a non-active one.
//! The registry backend lives in `quill::settings` (slice, PR #214). A
//! switch hands the outgoing client to the background
//! (`background_accounts`, `parity:notify-all-accounts`), persists the new
//! active account, and brings that account's background client forward or,
//! when none runs, starts one; the existing auth UI renders whatever TDLib
//! reports for it (fresh account → the phone/QR/code flow; returning
//! account → session restore). Hosted in a kit `Dialog` via `window.open_dialog` (the kit
//! Phase 2 redo pattern). Removing the active account is not offered in
//! the UI — switch away from it first. Any account can be renamed: the name
//! is Quill's local label, never sent to Telegram.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::shell::{DialogKind, QuillShell};
use super::*;
use crate::ui::recording_leave::MoveTo;
use crate::ui::status_note::StatusNote;
use gpui_kit::component::button::*;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::*;
use gpui_kit::*;
use quill::ids::AccountKey;
use quill::lang::{keys, tr, tr_with};
use quill::settings::{
    AccountRecord, active_account, add_account_to_sign_in, list_accounts, rename_account,
    safe_app_root, set_active_account,
};
use std::cell::Cell;
use std::rc::Rc;

/// What one account row of the dialog shows besides its name: at most one
/// row is mid-question at a time, so the dialog holds one of these.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum AccountRowEdit {
    #[default]
    None,
    /// A non-active account awaiting inline remove confirmation — no second
    /// `DialogKind` for what is a two-button inline question.
    ConfirmRemove(AccountKey),
    /// The account's name in `rename_name`, with Save and Cancel.
    Rename(AccountKey),
}

impl AccountRowEdit {
    fn removing(&self, key: &AccountKey) -> bool {
        matches!(self, Self::ConfirmRemove(k) if k == key)
    }

    fn renaming(&self, key: &AccountKey) -> bool {
        matches!(self, Self::Rename(k) if k == key)
    }
}

/// Whether the Accounts dialog is open, and what it holds while it is. One
/// value, replaced whole on open and on close, so a row question or an
/// error line never outlives the dialog.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum AccountsDialog {
    #[default]
    Closed,
    Open {
        row_edit: AccountRowEdit,
        /// Add/rename/remove failure text, shown inside the dialog. Switch
        /// failures close the dialog and go to the status-note path.
        error: Option<String>,
    },
}

impl AccountsDialog {
    /// The dialog just opened: no row question, no error.
    pub(crate) fn opened() -> Self {
        Self::Open {
            row_edit: AccountRowEdit::None,
            error: None,
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        matches!(self, Self::Open { .. })
    }

    /// The row question now, none while closed.
    pub(crate) fn row_edit(&self) -> AccountRowEdit {
        match self {
            Self::Open { row_edit, .. } => row_edit.clone(),
            Self::Closed => AccountRowEdit::None,
        }
    }

    pub(crate) fn error(&self) -> Option<&str> {
        match self {
            Self::Open { error, .. } => error.as_deref(),
            Self::Closed => None,
        }
    }

    /// Move to another row question; the error line belongs to the last one
    /// and goes with it.
    pub(crate) fn ask(&mut self, next: AccountRowEdit) {
        if let Self::Open { row_edit, error } = self {
            *row_edit = next;
            *error = None;
        }
    }

    /// Show a failure above the list, keeping the row question. While the
    /// dialog is closed there is nowhere to show it: the line comes back.
    pub(crate) fn fail(&mut self, line: String) -> Option<String> {
        match self {
            Self::Open { error, .. } => {
                *error = Some(line);
                None
            }
            Self::Closed => Some(line),
        }
    }
}

/// Slice parity:auth-multi-account: working state for the Accounts dialog.
pub(crate) struct AccountsUiState {
    pub(crate) dialog: AccountsDialog,
    pub(crate) add_name: Entity<TextareaState>,
    /// The new name while a row is in `AccountRowEdit::Rename`; Enter saves.
    pub(crate) rename_name: Entity<InputState>,
}

impl AccountsUiState {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<QuillApp>) -> Self {
        let add_name = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(tr(keys::Q_OPS_NAME_FOR_THE_NEW_ACCOUNT))
                .auto_grow(1, 1)
                .submit_on_enter(false)
        });
        let rename_name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr(keys::Q_OPS_ACCOUNT_DISPLAY_NAME))
                .submit_on_enter(false)
        });
        cx.subscribe_in(
            &rename_name,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.save_account_name(window, cx);
                }
            },
        )
        .detach();
        Self {
            dialog: AccountsDialog::Closed,
            add_name,
            rename_name,
        }
    }
}

impl QuillApp {
    /// Slice parity:auth-multi-account: open the Accounts dialog. The
    /// registry reads are local and synchronous — no TDLib round-trip.
    pub(crate) fn open_accounts(&mut self, cx: &mut Context<Self>) {
        if quill::agent::ui_driver::guard::refuse_hard_if_injecting(
            quill::agent::ui_driver::guard::HardSurface::Account,
        ) {
            return;
        }
        self.account.accounts.dialog = AccountsDialog::opened();
        self.open_box(DialogKind::Accounts);
        cx.notify();
    }

    /// Slice parity:auth-multi-account: close the dialog and drop its
    /// working state (pending remove confirm, error, add-name input).
    pub(crate) fn close_accounts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // box-host: this closes the box, nothing opens
        self.account.accounts.dialog = AccountsDialog::Closed;
        self.account
            .accounts
            .add_name
            .update(cx, |input, cx| input.set_value("", window, cx));
    }

    /// An add, rename or remove failure: above the list while the dialog is
    /// open, the status line when it already closed (a removal that fails
    /// after the user closed the dialog).
    pub(in crate::ui) fn fail_accounts_dialog(&mut self, line: String) {
        if let Some(line) = self.account.accounts.dialog.fail(line) {
            self.set_note(StatusNote::error(line));
        }
    }

    /// Slice parity:auth-multi-account: switch failure → the
    /// status line.
    fn fail_account_switch(
        &mut self,
        message: impl Into<String>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_note(StatusNote::error(message));
        cx.notify();
    }

    /// Slice parity:auth-multi-account: the documented switch flow —
    /// shutdown the current client, persist the new active account, start
    /// a fresh connect for it. The dialog closes first so the main UI
    /// (then the auth UI for the new account) is what the user sees;
    /// errors surface via the status line.
    ///
    /// Refused while locked: nothing behind the lock screen changes
    /// account (tdesktop empties the tray and Dock account items while
    /// locked, and a notification click only shows the window).
    pub(crate) fn switch_account(
        &mut self,
        key: &AccountKey,
        display_name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refused_while_locked() {
            return;
        }
        let (to, name) = (key.clone(), display_name.to_string());
        if self.hold_move(MoveTo::Account, cx, move |this, window, cx| {
            this.switch_account(&to, &name, window, cx);
        }) {
            return;
        }
        self.switch_account_even_locked(key, display_name, window, cx);
    }

    /// The switch itself. Only a ringing call's Answer calls it directly:
    /// calls stay usable under the lock, as tdesktop's call panel does,
    /// and the call is on the other account.
    pub(in crate::ui) fn switch_account_even_locked(
        &mut self,
        key: &AccountKey,
        _display_name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Every route (the switcher, the main menu, the tray, a ringing
        // call's Answer, a notification) ends here.
        use quill::agent::ui_driver::guard::{self, HardSurface};
        if guard::refuse_hard_if_injecting(HardSurface::Account) {
            return;
        }
        // The lock-screen log out is deleting every account's data; the
        // connection starts once it is gone.
        if self.background.wiping() {
            return;
        }
        // Everything that can fail comes first, while nothing has been torn
        // down: a refused switch leaves the account on screen, its chat and
        // its boxes as they were. After this the switch only moves state.
        let outgoing = self.current_account();
        let prepared = self.prepare_account_switch(key);
        if let Err(message) = &prepared
            && self.live.is_some()
        {
            self.fail_account_switch(message.clone(), window, cx);
            return;
        }
        // Boxes, viewers and the mini app act for the account on screen:
        // they end while `self.live` is still that account's client.
        self.end_account_surfaces(window, cx);
        // Without a client (a screenshot demo) there is nothing to keep, so
        // the screen is replaced even when the switch is refused.
        if let Err(message) = prepared {
            self.fail_account_switch(message, window, cx);
            return;
        }
        self.clear_device_qr();
        super::spoiler_fx::forget_reveals();
        self.close_accounts(window, cx);
        // Quill's notification windows point at the account on screen.
        self.close_all_notify_windows(cx);
        // `parity:notify-all-accounts`: the outgoing account stays connected
        // in the background, and an account already running there comes
        // forward as it is instead of restarting.
        self.retire_live_to_background(cx);
        quill::icon_badge::invalidate_icon_badge();
        self.disk_account_switched(key.clone(), cx);
        match self.take_background_live(key, cx) {
            Some(live) => self.adopt_live(live, cx),
            None => self.start_connection(cx),
        }
        // An account added and left before it signed in goes (#1590).
        if let Some(outgoing) = outgoing.filter(|outgoing| outgoing != key) {
            self.drop_unfinished_sign_in(&outgoing, cx);
        }
        cx.notify();
    }

    /// The checks and the write of a switch, before anything changes: the
    /// app root, the credentials, and recording `key` as the active
    /// account. The error is the line to show.
    fn prepare_account_switch(&self, key: &AccountKey) -> Result<(), String> {
        let root = self
            .accounts_root()
            .ok_or_else(|| tr(keys::Q_OPS_COULD_NOT_SWITCH_ACCOUNT_NO).to_string())?;
        if self.credentials.is_none() {
            return Err(tr(keys::Q_OPS_COULD_NOT_SWITCH_ACCOUNT_TELEGRAM).to_string());
        }
        set_active_account(&root, key).map_err(|e| {
            tr_with(
                keys::Q_OPS_COULD_NOT_SWITCH_ACCOUNT,
                &[("e", &e.to_string())],
            )
            .to_string()
        })
    }

    /// Slice parity:auth-multi-account: add a named account, then switch
    /// straight into it — the existing auth UI renders the phone/QR/code
    /// flow for the new account. It stays only once it signs in: its
    /// sign-in has a Back to the account it was added from
    /// (`sign_in_exit`).
    pub(crate) fn add_account_named(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Asked before the account is added: "Keep" leaves no trace of it.
        if self.hold_move(MoveTo::Account, cx, Self::add_account_named) {
            return;
        }
        let name = self
            .account
            .accounts
            .add_name
            .read(cx)
            .value()
            .trim()
            .to_string();
        if name.is_empty() {
            self.fail_accounts_dialog(tr(keys::Q_OPS_GIVE_THE_NEW_ACCOUNT_A).into());
            cx.notify();
            return;
        }
        let Some(root) = self.accounts_root() else {
            self.fail_accounts_dialog(tr(keys::Q_OPS_ACCOUNTS_ARE_UNAVAILABLE_NO_APP).into());
            cx.notify();
            return;
        };
        let from = self
            .current_account()
            .unwrap_or_else(|| active_account(&root));
        // tdesktop `Domain::maxAccounts`: three accounts, one more per
        // Premium account (this build only knows the connected one).
        let premium =
            usize::from(self.session().and_then(|s| s.payments.premium_option) == Some(true));
        if let Some(note) = quill::signin::add_account_blocker(list_accounts(&root).len(), premium)
        {
            self.fail_accounts_dialog(note);
            cx.notify();
            return;
        }
        match add_account_to_sign_in(&root, &name, &from) {
            Ok(key) => {
                self.account
                    .accounts
                    .add_name
                    .update(cx, |input, cx| input.set_value("", window, cx));
                self.switch_account(&key, &name, window, cx);
                // A refused switch (locked, no credentials, the registry
                // write failed) opened nothing for the new account: it
                // goes again rather than wait in the list for the next
                // start.
                if active_account(&root) != key
                    && let Err(e) = quill::settings::remove_account(&root, &key)
                {
                    eprintln!("quill: could not drop the account that was not opened: {e}");
                }
            }
            Err(e) => {
                self.fail_accounts_dialog(tr_with(
                    keys::Q_OPS_COULD_NOT_ADD_THE_ACCOUNT,
                    &[("e", &e.to_string())],
                ));
                cx.notify();
            }
        }
    }

    /// Put `record`'s row into rename mode with its current name selected.
    pub(super) fn start_account_rename(
        &mut self,
        record: &AccountRecord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.account
            .accounts
            .dialog
            .ask(AccountRowEdit::Rename(record.key.clone()));
        let input = self.account.accounts.rename_name.clone();
        let name = record.display_name.clone();
        input.update(cx, |input, cx| input.set_value(name, window, cx));
        window.defer(cx, move |window, cx| {
            input.update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            });
        });
        cx.notify();
    }

    /// Save the name typed into the row being renamed. A blank name or a
    /// failed write keeps the row open with the reason above the list.
    pub(crate) fn save_account_name(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let AccountRowEdit::Rename(key) = self.account.accounts.dialog.row_edit() else {
            return;
        };
        let name = self
            .account
            .accounts
            .rename_name
            .read(cx)
            .value()
            .trim()
            .to_string();
        if name.is_empty() {
            self.fail_accounts_dialog(tr(keys::Q_OPS_GIVE_THE_ACCOUNT_A_NAME).into());
            cx.notify();
            return;
        }
        let Some(root) = safe_app_root() else {
            self.fail_accounts_dialog(tr(keys::Q_OPS_ACCOUNTS_ARE_UNAVAILABLE_NO_APP).into());
            cx.notify();
            return;
        };
        match rename_account(&root, &key, &name) {
            Ok(()) => {
                self.account.accounts.dialog.ask(AccountRowEdit::None);
            }
            Err(e) => {
                self.fail_accounts_dialog(tr_with(
                    keys::Q_OPS_COULD_NOT_RENAME_THE_ACCOUNT,
                    &[("e", &e.to_string())],
                ));
            }
        }
        cx.notify();
    }

    /// Slice parity:auth-multi-account: remove a non-active account (the
    /// UI never offers the active one — switch away from it first).
    pub(crate) fn remove_account_key(&mut self, key: &AccountKey, cx: &mut Context<Self>) {
        let Some(root) = self.accounts_root() else {
            self.fail_accounts_dialog(tr(keys::Q_OPS_ACCOUNTS_ARE_UNAVAILABLE_NO_APP).into());
            cx.notify();
            return;
        };
        self.remove_account_in(root, key, cx);
    }

    /// The row of the account being renamed: the name field, Save, Cancel.
    fn account_rename_row(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.account.accounts.rename_name)
                        .aria_label(tr(keys::Q_OPS_ACCOUNT_DISPLAY_NAME)),
                ),
            )
            .child(
                Button::new("accounts-rename-save")
                    .label(tr(keys::SETTINGS_SAVE))
                    .primary()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.save_account_name(window, cx);
                    })),
            )
            .child(
                Button::new("accounts-rename-cancel")
                    .label(tr(keys::CANCEL))
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.account.accounts.dialog.ask(AccountRowEdit::None);
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    /// One account row: name, the active badge or Switch/Remove actions,
    /// Rename, and the inline remove confirm.
    fn account_row(
        &self,
        record: &AccountRecord,
        is_active: bool,
        edit: &AccountRowEdit,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if edit.renaming(&record.key) {
            return self.account_rename_row(cx);
        }
        let confirming_remove = edit.removing(&record.key);
        let name = if record.display_name.trim().is_empty() {
            record.key.to_string()
        } else {
            record.display_name.clone()
        };
        let mut row = div().flex().flex_col().gap_1();
        let rename = Button::new(format!("accounts-rename-{}", record.key))
            .label(tr(keys::Q_PREFS_RENAME))
            .ghost()
            .on_click({
                let record = record.clone();
                cx.listener(move |this, _, window, cx| {
                    this.start_account_rename(&record, window, cx);
                })
            });
        let actions: AnyElement = if is_active {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(tr(keys::Q_OPS_ACTIVE_2)),
                )
                .child(rename)
                .into_any_element()
        } else {
            let key_switch = record.key.clone();
            let name_c = name.clone();
            let key_remove_arm = record.key.clone();
            div()
                .flex()
                .gap_2()
                .child(
                    Button::new(format!("accounts-switch-{key_switch}"))
                        .label(tr(keys::Q_OPS_SWITCH))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.switch_account(&key_switch, &name_c, window, cx);
                        })),
                )
                .child(rename)
                .child(
                    Button::new(format!("accounts-remove-{key_remove_arm}"))
                        .label(tr(keys::BOX_REMOVE))
                        .ghost()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.account
                                .accounts
                                .dialog
                                .ask(AccountRowEdit::ConfirmRemove(key_remove_arm.clone()));
                            cx.notify();
                        })),
                )
                .into_any_element()
        };
        // Another account's unread counter or status
        // (`parity:notify-all-accounts`).
        let badge = (!is_active)
            .then(|| self.background_account_badge(&record.key, cx))
            .flatten();
        row = row.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .child(
                            div()
                                .font_semibold()
                                .text_sm()
                                .truncate()
                                .child(super::bidi_line::name_line(name.clone())),
                        )
                        .children(badge),
                )
                .child(actions),
        );
        if confirming_remove {
            let key_confirm = record.key.clone();
            let key_cancel = record.key.clone();
            row = row.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!(
                                "Remove “{name}”? This deletes its local data. Telegram-side data is untouched."
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                Button::new(format!("accounts-remove-confirm-{key_confirm}"))
                                    .label(tr(keys::BOX_REMOVE))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.remove_account_key(&key_confirm, cx);
                                    })),
                            )
                            .child(
                                Button::new(format!("accounts-remove-cancel-{key_cancel}"))
                                    .label(tr(keys::CANCEL))
                                    .ghost()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.account.accounts.dialog.ask(AccountRowEdit::None);
                                        cx.notify();
                                    })),
                            ),
                    ),
            );
        }
        row.into_any_element()
    }

    /// Slice parity:auth-multi-account: the Accounts dialog, hosted in a
    /// kit `Dialog` via `window.open_dialog` (the kit Phase 2 redo
    /// pattern). Esc / backdrop / ✕ clear state via `on_close`.
    pub(crate) fn build_accounts_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::Accounts, |this, window, cx| {
                this.close_accounts(window, cx);
            });
        app.update(cx, |this, cx| {
            let root = safe_app_root();
            let accounts: Vec<AccountRecord> = root
                .as_ref()
                .map(|root| list_accounts(root))
                .unwrap_or_default();
            let active: Option<AccountKey> = root.as_ref().map(|root| active_account(root));
            let error = this.account.accounts.dialog.error().map(str::to_owned);
            let row_edit = this.account.accounts.dialog.row_edit();
            let mut body = div().flex().flex_col().gap_3();
            if let Some(line) = error {
                body = body.child(
                    div()
                        .text_xs()
                        .text_color(danger())
                        .child(tr_with(keys::Q_OPS_ERROR_2, &[("line", &line.to_string())])),
                );
            }
            for record in &accounts {
                let is_active = active.as_ref().is_some_and(|a| a == &record.key);
                body = body.child(this.account_row(record, is_active, &row_edit, cx));
            }
            body = body
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(tr(keys::Q_OPS_ACCOUNTS_YOU_ARE_NOT_USING)),
                )
                .child(
                    div()
                        .font_semibold()
                        .text_sm()
                        .child(tr(keys::Q_OPS_ADD_ANOTHER_ACCOUNT)),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(tr_with(
                            keys::Q_LEFTOVERS_ACCOUNT_LIMIT_ABOUT,
                            &[
                                ("limit", &(quill::signin::MAX_ACCOUNTS).to_string()),
                                (
                                    "premium_limit",
                                    &(quill::signin::MAX_ACCOUNTS_PREMIUM).to_string(),
                                ),
                            ],
                        )),
                )
                .child(
                    Textarea::new(&this.account.accounts.add_name)
                        .aria_label(tr(keys::Q_OPS_ACCOUNT_DISPLAY_NAME))
                        .h(px(40.)),
                )
                .child(
                    Button::new("accounts-add")
                        .label(tr(keys::Q_OPS_ADD_ACCOUNT))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.add_account_named(window, cx);
                        })),
                );
            let footer = div().flex().justify_end().child(
                Button::new("close-accounts")
                    .label(tr(keys::CLOSE))
                    .ghost()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_accounts(window, cx);
                        this.close_kit_dialog_if_done(DialogKind::Accounts, window, cx);
                    })),
            );
            dialog
                .overlay(true)
                .title(crate::ui::shell::dialog_title(tr(keys::Q_OPS_ACCOUNTS)))
                .content(crate::ui::shell::scrollable_dialog_content({
                    // `content` needs an `Fn` closure, but the body is built once
                    // per dialog render — hand it over through a one-shot cell.
                    let body = Rc::new(Cell::new(Some(body.into_any_element())));
                    move |content, _, _| {
                        let body = body.take().unwrap_or_else(|| div().into_any_element());
                        content.child(body)
                    }
                }))
                .footer(footer)
                .on_close(on_close)
        })
    }
}

crate::ui::shell::register_dialogs! {
    /// Slice parity:auth-multi-account (UI): the Accounts dialog (list /
    /// switch / add / remove accounts).
    Accounts => DialogSpec::new(
        // Slice parity:auth-multi-account (UI): accounts sit with the
        // other settings-level dialogs (lowest priority band).
        7000,
        |app| app.account.accounts.dialog.is_open(),
        QuillApp::build_accounts_dialog,
    )
    .close(|app, window, cx| app.close_accounts(window, cx)),
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod tests {
    use super::{AccountRowEdit, AccountsDialog};
    use quill::ids::AccountKey;

    #[test]
    fn the_dialog_value_carries_its_row_question_and_error() {
        let key = AccountKey::new("a1").expect("valid id");
        let mut dialog = AccountsDialog::opened();
        dialog.ask(AccountRowEdit::ConfirmRemove(key.clone()));
        assert_eq!(dialog.fail("boom".into()), None);
        assert_eq!(dialog.error(), Some("boom"));
        assert_eq!(
            dialog.row_edit(),
            AccountRowEdit::ConfirmRemove(key.clone())
        );
        // The next question drops the last one's error line.
        dialog.ask(AccountRowEdit::Rename(key));
        assert_eq!(dialog.error(), None);
        // Closing leaves nothing behind, and a failure with no dialog comes
        // back for the status line.
        dialog = AccountsDialog::Closed;
        assert_eq!(dialog.row_edit(), AccountRowEdit::None);
        assert_eq!(dialog.fail("late".into()), Some("late".into()));
        dialog.ask(AccountRowEdit::None);
        assert!(!dialog.is_open());
        assert!(AccountsDialog::opened().error().is_none());
    }
}
