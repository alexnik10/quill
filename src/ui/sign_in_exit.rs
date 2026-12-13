//! Leaving a sign-in, and never keeping one account twice (#1590, #1591).
//!
//! Telegram Desktop's intro has a Back that returns to the last signed-in
//! account and drops the account being added
//! (`Intro::Widget::backRequested`). Its phone step checks the number
//! against every signed-in account of the same environment before asking
//! for a code, and switches to the match instead (`PhoneWidget::submit`);
//! a sign-in that turns out to be an account already signed in (a QR login,
//! a number written another way) is logged out again and the existing
//! account comes forward (`Step::finish`). Quill does the same:
//!
//! - The sign-in card shows "Back to <account>" while another account can
//!   take the screen ([`QuillApp::sign_in_escape`]).
//! - Any switch away from an account added and not signed in yet removes
//!   it ([`QuillApp::drop_unfinished_sign_in`]); one that did sign in (a
//!   duplicate) is logged out first, so its new session does not stay on
//!   the server. `logOut` revokes only this client's own authorization;
//!   the existing account's TDLib client and session are untouched.
//! - The registry side (`quill::settings::sign_in`) keeps the account to go
//!   back to, and the next start drops what the last run left unfinished.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use crate::ui::status_note::StatusNote;
use gpui_kit::*;
use quill::ids::AccountKey;
use quill::lang::{keys, tr};
use quill::settings::{
    AccountRecord, finish_sign_in, is_signing_in, list_accounts, sign_in_back_to,
};
use quill::telegram::envelope::AuthorizationState;

/// The account on screen signed in as a Telegram user that `existing` is
/// already signed in as. The next render (which has the window a switch
/// needs) goes to `existing`, and the switch logs `account` out and
/// removes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::ui) struct DuplicateSignIn {
    pub(in crate::ui) account: AccountKey,
    pub(in crate::ui) existing: AccountKey,
}

/// What Quill knows of another account that is signed in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::ui) struct SignedInAccount {
    pub(in crate::ui) key: AccountKey,
    pub(in crate::ui) user_id: Option<i64>,
    /// As TDLib gives it (digits), empty while unknown.
    pub(in crate::ui) phone: String,
    /// Connects to the test environment.
    pub(in crate::ui) test: bool,
}

/// The signed-in account of the same environment whose number is `phone`,
/// however either is written.
pub(in crate::ui) fn account_with_phone(
    others: &[SignedInAccount],
    phone: &str,
    test: bool,
) -> Option<AccountKey> {
    let digits = quill::phone::digits_only(phone);
    if digits.is_empty() {
        return None;
    }
    others
        .iter()
        .find(|other| other.test == test && quill::phone::digits_only(&other.phone) == digits)
        .map(|other| other.key.clone())
}

/// The signed-in account of the same environment that is `user_id`.
pub(in crate::ui) fn account_with_user(
    others: &[SignedInAccount],
    user_id: i64,
    test: bool,
) -> Option<AccountKey> {
    others
        .iter()
        .find(|other| other.test == test && other.user_id == Some(user_id))
        .map(|other| other.key.clone())
}

impl QuillApp {
    /// Every other account that is signed in, as far as Quill knows. One
    /// whose background client runs (signed in, or restoring its session)
    /// gives its session's user id and number. One with no client running
    /// (still being prepared, waiting for a restart, or failed to start)
    /// counts by its local database and the folder's recorded owner. One
    /// whose client found it signed out or needing a sign-in does not
    /// count, nor does an account still being added.
    pub(in crate::ui) fn signed_in_others(&self, except: &AccountKey) -> Vec<SignedInAccount> {
        use super::background_accounts::{ClientStage, Down};
        let Some(root) = self.accounts_root() else {
            return Vec::new();
        };
        let owner = |key: &AccountKey| quill::account_data::owner(&root, key);
        list_accounts(&root)
            .into_iter()
            .filter(|record| &record.key != except && !is_signing_in(&root, &record.key))
            .filter_map(|record| {
                let key = record.key;
                let stage = self.background.client(&key).map(|client| &client.stage);
                let (user_id, phone) = match stage {
                    Some(ClientStage::Connecting(live) | ClientStage::Ready(live)) => {
                        let session = &live.driver.session;
                        let phone = session
                            .my_user_id
                            .and_then(|me| session.user(me))
                            .map(|user| user.phone_number.clone())
                            .unwrap_or_default();
                        (session.my_user_id.or_else(|| owner(&key)), phone)
                    }
                    Some(ClientStage::Down(Down::SignedOut | Down::NeedsSignIn)) => return None,
                    Some(ClientStage::Down(Down::Failed(_))) | None => {
                        if !quill::settings::AccountPaths::for_root(&root, &key).database_exists() {
                            return None;
                        }
                        (Some(owner(&key)?), String::new())
                    }
                };
                Some(SignedInAccount {
                    test: quill::advanced::test_environment::account_is_test(&root, &key),
                    key,
                    user_id,
                    phone,
                })
            })
            .collect()
    }

    /// The account the sign-in card's Back goes to, while the account on
    /// screen is signing in: the one it was added from, or for an account
    /// that needs signing in again (signed out, or left mid-add by an older
    /// Quill), another account that is signed in.
    pub(in crate::ui) fn sign_in_escape(&self) -> Option<AccountRecord> {
        if matches!(self.current_auth(), AuthorizationState::Ready) {
            return None;
        }
        let root = self.accounts_root()?;
        let current = self.current_account()?;
        // An account being added has nothing to lose: Back works also while
        // its connection is still starting or has failed.
        if let Some(target) = sign_in_back_to(&root, &current) {
            return list_accounts(&root)
                .into_iter()
                .find(|record| record.key == target);
        }
        // Any other account only at a step that asks the user something:
        // one restoring its session (parameters, connecting, closing) is
        // signed in, and a click there would switch away from it.
        if !matches!(
            self.current_auth(),
            AuthorizationState::WaitPhoneNumber
                | AuthorizationState::WaitCode { .. }
                | AuthorizationState::WaitPassword { .. }
                | AuthorizationState::WaitOtherDeviceConfirmation { .. }
                | AuthorizationState::WaitEmailAddress
                | AuthorizationState::WaitEmailCode { .. }
                | AuthorizationState::WaitRegistration { .. }
                | AuthorizationState::WaitPremiumPurchase { .. }
        ) {
            return None;
        }
        let target = self
            .background
            .clients()
            .iter()
            .find(|client| client.key != current && client.live().is_some())
            .map(|client| client.key.clone())?;
        list_accounts(&root)
            .into_iter()
            .find(|record| record.key == target)
    }

    /// The sign-in card's Back: switch to `to`. The switch removes the
    /// account on screen when it was being added.
    pub(in crate::ui) fn leave_sign_in(
        &mut self,
        to: &AccountRecord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.switch_account(&to.key, &to.display_name, window, cx);
    }

    /// The phone step's check (#1591): a number another signed-in account
    /// of the same environment has sends no code; Quill goes to that
    /// account instead and says why. Whether it did.
    pub(in crate::ui) fn switch_if_phone_signed_in(
        &mut self,
        phone: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (Some(root), Some(current)) = (self.accounts_root(), self.current_account()) else {
            return false;
        };
        let test = quill::advanced::test_environment::account_is_test(&root, &current);
        let others = self.signed_in_others(&current);
        let Some(existing) = account_with_phone(&others, phone, test) else {
            return false;
        };
        self.go_to_existing_account(&existing, window, cx)
    }

    /// The account on screen moved from `prev` to `now`. When a person
    /// just signed in on it (`SignInOrigin::Fresh`: a phone, code, QR or
    /// password step this run) as a Telegram user another signed-in
    /// account of the same environment already is (#1591), the next render
    /// goes to that one and logs this one out. Otherwise an account being
    /// added stays. A session TDLib resumed is never checked: it signed in
    /// before. TDLib sets `my_id` before it reports Ready; without it the
    /// account is kept.
    pub(in crate::ui) fn after_sign_in(
        &mut self,
        prev: &AuthorizationState,
        now: &AuthorizationState,
    ) {
        if prev == now || !matches!(now, AuthorizationState::Ready) {
            return;
        }
        let Some(root) = self.accounts_root() else {
            return;
        };
        let Some((key, me, origin)) = self.session().map(|session| {
            (
                session.account.clone(),
                session.my_user_id,
                session.sign_in_origin,
            )
        }) else {
            return;
        };
        let adding = is_signing_in(&root, &key);
        let fresh = origin == quill::account_data::SignInOrigin::Fresh;
        if !adding && !fresh {
            return;
        }
        let test = quill::advanced::test_environment::account_is_test(&root, &key);
        let existing = me
            .filter(|_| fresh)
            .and_then(|me| account_with_user(&self.signed_in_others(&key), me, test));
        if let Some(existing) = existing {
            self.background.duplicate_sign_in = Some(DuplicateSignIn {
                account: key,
                existing,
            });
            return;
        }
        if !adding {
            return;
        }
        if let Err(err) = finish_sign_in(&root, &key) {
            self.set_note(StatusNote::error(quill::lang::tr_with(
                keys::Q_PREFS_COULDNT_SAVE_SETTINGS,
                &[("err", &err.to_string())],
            )));
        }
    }

    /// At render: go from a duplicate sign-in to the account it duplicates.
    /// Under the lock it waits for the unlock; one whose account already
    /// left the screen is dropped.
    pub(in crate::ui) fn flush_duplicate_sign_in(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(duplicate) = self.background.duplicate_sign_in.clone() else {
            return;
        };
        if self.refused_while_locked() {
            return;
        }
        self.background.duplicate_sign_in = None;
        if self.current_account().as_ref() != Some(&duplicate.account) {
            return;
        }
        // An account being added goes with the switch
        // (`drop_unfinished_sign_in`). One already in the list keeps its
        // slot: only its new session is logged out, and the slot shows
        // "Signed out" like any other.
        if self.go_to_existing_account(&duplicate.existing, window, cx) {
            self.log_out_in_background(&duplicate.account);
        }
    }

    /// Log out `key`'s background client when it is signed in, revoking
    /// only its own authorization on the server.
    fn log_out_in_background(&mut self, key: &AccountKey) {
        if let Some(live) = self
            .background
            .clients_mut()
            .iter_mut()
            .find(|client| &client.key == key)
            .and_then(|client| client.live_mut())
            .filter(|live| matches!(live.driver.session.auth, AuthorizationState::Ready))
            && let Err(err) = live.driver.request_logout()
        {
            eprintln!("quill: could not log the duplicate sign-in out: {err:?}");
        }
    }

    /// Switch to `existing` because the account on screen is it already,
    /// with a note that says so. Whether the switch happened.
    fn go_to_existing_account(
        &mut self,
        existing: &AccountKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.switch_account(existing, "", window, cx);
        // A switch that went through recorded `existing` as the account
        // Quill opens on.
        let switched = self
            .accounts_root()
            .is_some_and(|root| &quill::settings::active_account(&root) == existing);
        if switched {
            self.set_note(StatusNote::info(tr(keys::Q_MISC_ACCOUNT_ALREADY_SIGNED_IN)));
        }
        cx.notify();
        switched
    }

    /// `key` left the screen. When it was being added and never finished,
    /// it goes: logged out first when it got as far as signing in (a
    /// duplicate), so its new session is revoked on the server, then
    /// removed with its folder once its client has closed.
    pub(in crate::ui) fn drop_unfinished_sign_in(
        &mut self,
        key: &AccountKey,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.accounts_root() else {
            return;
        };
        if !is_signing_in(&root, key) {
            return;
        }
        self.log_out_in_background(key);
        self.remove_account_in(root, key, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{SignedInAccount, account_with_phone, account_with_user};
    use quill::ids::AccountKey;

    fn other(key: &str, user_id: Option<i64>, phone: &str, test: bool) -> SignedInAccount {
        SignedInAccount {
            key: AccountKey(key.into()),
            user_id,
            phone: phone.into(),
            test,
        }
    }

    /// #1591, the phone step: the number as typed (spaces, a plus, dashes)
    /// matches the one TDLib gives as digits, and only in the same
    /// environment.
    #[test]
    fn a_number_already_signed_in_is_found_however_it_is_written() {
        let others = [
            other("primary", Some(1), "", false),
            other("account-1", Some(2), "15551234567", false),
            other("account-2", Some(3), "4915112345678", true),
        ];
        assert_eq!(
            account_with_phone(&others, "+1 555-123-4567", false),
            Some(AccountKey("account-1".into()))
        );
        assert_eq!(account_with_phone(&others, "+49 151 12345678", false), None);
        assert_eq!(
            account_with_phone(&others, "+49 151 12345678", true),
            Some(AccountKey("account-2".into()))
        );
        // An account whose number is not known yet matches nothing.
        assert_eq!(account_with_phone(&others, "", false), None);
        assert_eq!(account_with_phone(&others, "+1 555 000 0000", false), None);
    }

    /// #1591, after the sign-in: a QR login names no number, so the user
    /// id decides, again only in the same environment.
    #[test]
    fn a_user_already_signed_in_is_found_by_id() {
        let others = [
            other("primary", Some(7), "", false),
            other("account-1", None, "", false),
            other("account-2", Some(9), "", true),
        ];
        assert_eq!(
            account_with_user(&others, 7, false),
            Some(AccountKey("primary".into()))
        );
        assert_eq!(account_with_user(&others, 9, false), None);
        assert_eq!(account_with_user(&others, 8, false), None);
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "sign_in_exit_tests.rs"]
mod gpui_tests;
