//! Accounts added from the Accounts list that have not signed in yet.
//!
//! tdesktop keeps an account it is adding only once it has signed in: its
//! intro has a Back that returns to the last signed-in account and drops
//! the new one (`Intro::Widget::backRequested`,
//! `Main::Domain::removeRedundantAccounts`), and nothing unsigned is
//! restored at the next start. Quill records such an account as
//! [`AccountEntry::SigningIn`] with the account to go back to. Signing in
//! makes it a plain entry ([`finish_sign_in`]); leaving it removes it; a
//! start that finds one left by the last run removes it before any client
//! opens it and starts on the account it came from
//! ([`abandon_sign_ins`]), so a half-finished add never becomes the
//! account Quill opens on.

use super::*;

/// Add an account to sign in to, coming from `from`: it is listed (and
/// shows in the Accounts list) but goes again unless it signs in. Leaving
/// it returns to `from`, or to where `from` itself would return when it is
/// still signing in too.
pub fn add_account_to_sign_in(
    app_root: &Path,
    display_name: &str,
    from: &AccountKey,
) -> std::io::Result<AccountKey> {
    add_entry(app_root, display_name, |record, registry| {
        let back_to = registry
            .signing_in_back_to(from)
            .unwrap_or_else(|| from.clone());
        AccountEntry::SigningIn { record, back_to }
    })
}

/// Whether `key` is an account added from the Accounts list that has not
/// signed in yet.
pub fn is_signing_in(app_root: &Path, key: &AccountKey) -> bool {
    load_registry(app_root).signing_in_back_to(key).is_some()
}

/// Where leaving `key`'s sign-in goes: the account it was added from when
/// that is still listed, else the first other account that is not signing
/// in. `None` when `key` is not signing in, or no account is left to go to.
pub fn sign_in_back_to(app_root: &Path, key: &AccountKey) -> Option<AccountKey> {
    load_registry(app_root).sign_in_target(key)
}

/// `key` signed in: it stays like any other account. Nothing to do when it
/// was not signing in.
pub fn finish_sign_in(app_root: &Path, key: &AccountKey) -> std::io::Result<()> {
    update_registry(app_root, |registry| {
        let mut changed = false;
        for entry in &mut registry.entries {
            if let AccountEntry::SigningIn { record, .. } = entry
                && &record.key == key
            {
                *entry = AccountEntry::Listed(record.clone());
                changed = true;
            }
        }
        Ok(changed)
    })
}

/// At the start of a run, before any client opens: every account the last
/// run was still signing in to is removed (its folder is owed for deletion,
/// which the startup sweep does), and when it was the startup account,
/// Quill starts on the account it was added from instead. One that is the
/// only account left stays as a plain account. Returns the removed keys.
pub fn abandon_sign_ins(app_root: &Path) -> std::io::Result<Vec<AccountKey>> {
    let mut removed = Vec::new();
    update_registry::<std::io::Error>(app_root, |registry| {
        let keys: Vec<AccountKey> = registry
            .entries
            .iter()
            .filter(|e| matches!(e, AccountEntry::SigningIn { .. }))
            .map(|e| e.key().clone())
            .collect();
        for key in &keys {
            match registry.sign_in_target(key) {
                Some(target) => {
                    if registry.active.as_ref() == Some(key) {
                        registry.active = Some(target);
                    }
                    registry.remove_listed(key);
                    removed.push(key.clone());
                }
                None => {
                    for entry in &mut registry.entries {
                        if let AccountEntry::SigningIn { record, .. } = entry
                            && &record.key == key
                        {
                            *entry = AccountEntry::Listed(record.clone());
                        }
                    }
                }
            }
        }
        Ok(!keys.is_empty())
    })?;
    Ok(removed)
}

impl AccountRegistry {
    /// The recorded return of `key`, while it is signing in.
    fn signing_in_back_to(&self, key: &AccountKey) -> Option<AccountKey> {
        self.entries.iter().find_map(|entry| match entry {
            AccountEntry::SigningIn { record, back_to } if &record.key == key => {
                Some(back_to.clone())
            }
            _ => None,
        })
    }

    /// [`sign_in_back_to`] on this registry.
    fn sign_in_target(&self, key: &AccountKey) -> Option<AccountKey> {
        let back_to = self.signing_in_back_to(key)?;
        let settled = |k: &AccountKey| {
            k != key
                && self.entries.iter().any(|e| {
                    matches!(e, AccountEntry::Listed(r) | AccountEntry::WipeOnNextStart(r) if &r.key == k)
                })
        };
        if settled(&back_to) {
            return Some(back_to);
        }
        self.entries
            .iter()
            .map(AccountEntry::key)
            .find(|k| settled(k))
            .cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_root(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "quill-sign-in-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn database(root: &Path, key: &AccountKey) {
        let db = AccountPaths::for_root(root, key).tdlib_database;
        std::fs::create_dir_all(&db).unwrap();
        std::fs::write(db.join("td.binlog"), b"x").unwrap();
    }

    /// The add survives a reload of `accounts.json`, signing in keeps it,
    /// and only then is it an account the next start opens.
    #[test]
    fn an_added_account_stays_once_it_signed_in() {
        let root = tmp_root("finish");
        let primary = AccountKey::primary();
        let added = add_account_to_sign_in(&root, "Work", &primary).unwrap();
        set_active_account(&root, &added).unwrap();
        assert!(is_signing_in(&root, &added));
        assert_eq!(sign_in_back_to(&root, &added), Some(primary.clone()));
        let saved = std::fs::read_to_string(root.join("accounts.json")).unwrap();
        assert!(saved.contains("signing_in"), "{saved}");
        finish_sign_in(&root, &added).unwrap();
        assert!(!is_signing_in(&root, &added));
        assert_eq!(abandon_sign_ins(&root).unwrap(), Vec::<AccountKey>::new());
        assert_eq!(active_account(&root), added, "a signed-in add is kept");
        assert_eq!(list_accounts(&root).len(), 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// #1590: Quill quit on "Enter your password" of a second account. The
    /// next start opens the signed-in account and owes the abandoned
    /// account's folder to the sweep, which runs before any client opens.
    #[test]
    fn a_start_after_an_unfinished_add_opens_the_signed_in_account() {
        let root = tmp_root("restart");
        let primary = AccountKey::primary();
        database(&root, &primary);
        let added = add_account_to_sign_in(&root, "Work", &primary).unwrap();
        database(&root, &added);
        set_active_account(&root, &added).unwrap();

        assert_eq!(abandon_sign_ins(&root).unwrap(), vec![added.clone()]);
        assert_eq!(active_account(&root), primary);
        assert_eq!(
            list_accounts(&root)
                .into_iter()
                .map(|r| r.key)
                .collect::<Vec<_>>(),
            vec![primary.clone()]
        );
        assert_eq!(pending_deletes(&root), vec![added.clone()]);
        // The sweep's own steps.
        delete_account_folder(&root, &added).unwrap();
        finish_pending_delete(&root, &added).unwrap();
        assert!(!AccountPaths::for_root(&root, &added).root.exists());
        assert!(AccountPaths::for_root(&root, &primary).database_exists());
        assert!(pending_deletes(&root).is_empty());
        // Nothing is left to abandon on the start after.
        assert!(abandon_sign_ins(&root).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// An add started from another unfinished add returns to the account
    /// the first one came from; with that one removed meanwhile, to any
    /// other account; and the only account left is never removed.
    #[test]
    fn the_return_skips_unfinished_and_removed_accounts() {
        let root = tmp_root("chain");
        let primary = AccountKey::primary();
        let first = add_account_to_sign_in(&root, "One", &primary).unwrap();
        let second = add_account_to_sign_in(&root, "Two", &first).unwrap();
        assert_eq!(sign_in_back_to(&root, &second), Some(primary.clone()));

        let work = add_account(&root, "Work").unwrap();
        set_active_account(&root, &work).unwrap();
        // Primary goes: the return falls back to a settled account.
        begin_remove_account(&root, &primary).unwrap();
        assert_eq!(sign_in_back_to(&root, &first), Some(work.clone()));

        assert_eq!(
            abandon_sign_ins(&root).unwrap(),
            vec![first.clone(), second.clone()]
        );
        assert_eq!(active_account(&root), work);
        let _ = std::fs::remove_dir_all(&root);

        let root = tmp_root("alone");
        let only = add_account_to_sign_in(&root, "Two", &primary).unwrap();
        begin_remove_account(&root, &primary).unwrap();
        assert_eq!(sign_in_back_to(&root, &only), None);
        assert!(abandon_sign_ins(&root).unwrap().is_empty());
        assert_eq!(active_account(&root), only);
        assert!(!is_signing_in(&root, &only), "kept as a plain account");
        let _ = std::fs::remove_dir_all(&root);
    }
}
