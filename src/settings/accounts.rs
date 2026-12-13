//! Account paths and the multi-account registry.
use super::*;

mod deletion;
pub use deletion::*;
mod sign_in;
pub use sign_in::*;

#[derive(Debug, Clone)]
pub struct AccountPaths {
    pub root: PathBuf,
    pub tdlib_database: PathBuf,
    pub tdlib_files: PathBuf,
    pub app_thumbnails: PathBuf,
    pub exports: PathBuf,
}

impl AccountPaths {
    pub fn for_root(app_root: &Path, account: &AccountKey) -> Self {
        Self::in_folder(app_root.join("accounts").join(&account.0))
    }

    /// The layout under `root`, any folder.
    pub(crate) fn in_folder(root: PathBuf) -> Self {
        Self {
            tdlib_database: root.join("tdlib"),
            tdlib_files: root.join("files"),
            app_thumbnails: root.join("thumbnails"),
            exports: root.join("exports"),
            root,
        }
    }

    pub fn database_exists(&self) -> bool {
        self.tdlib_database.join("db.sqlite").exists()
            || self.tdlib_database.join("td.binlog").exists()
            || directory_nonempty(&self.tdlib_database)
    }
}

fn directory_nonempty(path: &Path) -> bool {
    std::fs::read_dir(path)
        .ok()
        .map(|mut it| it.next().is_some())
        .unwrap_or(false)
}

/// Multi-account registry (`accounts.json` at the app root, next to
/// `accounts/`). Missing or corrupt files fall back to `[primary]` — prefs
/// must not block startup.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AccountRecord {
    pub key: AccountKey,
    pub display_name: String,
}

/// What the registry holds for one account key. Listing and a folder
/// owed for deletion are one stage per key, not two lists kept in step.
#[derive(Debug, Clone, PartialEq, Eq)]
enum AccountEntry {
    /// In the account list.
    Listed(AccountRecord),
    /// In the list, added from the Accounts list and not signed in yet.
    /// Leaving it (Back, a switch, a quit) removes it, and Quill goes back
    /// to `back_to` ([`sign_in`]).
    SigningIn {
        record: AccountRecord,
        back_to: AccountKey,
    },
    /// Out of the list; its folder is still to be deleted
    /// ([`begin_remove_account`]).
    Removing(AccountKey),
    /// In the list, and its folder is wiped before any client opens it
    /// again ([`mark_for_deletion`]: the lock-screen log out).
    WipeOnNextStart(AccountRecord),
}

impl AccountEntry {
    fn key(&self) -> &AccountKey {
        match self {
            Self::Listed(record)
            | Self::SigningIn { record, .. }
            | Self::WipeOnNextStart(record) => &record.key,
            Self::Removing(key) => key,
        }
    }

    fn record(&self) -> Option<&AccountRecord> {
        match self {
            Self::Listed(record)
            | Self::SigningIn { record, .. }
            | Self::WipeOnNextStart(record) => Some(record),
            Self::Removing(_) => None,
        }
    }

    fn is_pending(&self) -> bool {
        matches!(self, Self::Removing(_) | Self::WipeOnNextStart(_))
    }
}

/// `accounts.json` as written: the list and the folders owed beside it.
/// [`AccountRegistry`] keeps both as one entry per key.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct RegistryFile {
    accounts: Vec<AccountRecord>,
    #[serde(default)]
    active: Option<AccountKey>,
    /// tdesktop `notifyFromAll` (Settings > Notifications > "Show
    /// notifications from: All accounts"), app-wide like tdesktop's.
    #[serde(default = "default_true")]
    notify_from_all: bool,
    /// tdesktop `desktopNotify` (Desktop notifications, the tray's
    /// Disable notifications), app-wide like tdesktop's. `None` until it
    /// is first switched here: each account then keeps the value its own
    /// `prefs.json` had from earlier versions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    desktop_notifications: Option<bool>,
    /// Account folders to delete before any client opens them again
    /// (`deletion`): a removal or log-out whose TDLib client was still
    /// closing when the app quit finishes on the next start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pending_deletes: Vec<AccountKey>,
    /// Accounts of `accounts` added from the Accounts list and not signed
    /// in yet, each with the account a Back (or the next start) returns to.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    signing_in: Vec<SignInReturn>,
}

/// One entry of `signing_in` in `accounts.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SignInReturn {
    key: AccountKey,
    back_to: AccountKey,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(from = "RegistryFile", into = "RegistryFile")]
struct AccountRegistry {
    entries: Vec<AccountEntry>,
    /// The startup account: always one of the listed ones once tidied.
    active: Option<AccountKey>,
    notify_from_all: bool,
    desktop_notifications: Option<bool>,
}

impl From<RegistryFile> for AccountRegistry {
    fn from(file: RegistryFile) -> Self {
        // Hand-edited garbage and duplicate keys are dropped here.
        let mut owed = std::collections::HashSet::new();
        let pending: Vec<AccountKey> = file
            .pending_deletes
            .into_iter()
            .filter(|key| AccountKey::new(&key.0).is_some() && owed.insert(key.clone()))
            .collect();
        let signing_in: std::collections::HashMap<AccountKey, AccountKey> = file
            .signing_in
            .into_iter()
            .filter(|s| AccountKey::new(&s.back_to.0).is_some() && s.key != s.back_to)
            .map(|s| (s.key, s.back_to))
            .collect();
        let mut seen = std::collections::HashSet::new();
        let mut entries: Vec<AccountEntry> = file
            .accounts
            .into_iter()
            .filter(|r| AccountKey::new(&r.key.0).is_some() && seen.insert(r.key.clone()))
            .map(|record| {
                if owed.contains(&record.key) {
                    AccountEntry::WipeOnNextStart(record)
                } else if let Some(back_to) = signing_in.get(&record.key) {
                    AccountEntry::SigningIn {
                        back_to: back_to.clone(),
                        record,
                    }
                } else {
                    AccountEntry::Listed(record)
                }
            })
            .collect();
        entries.extend(
            pending
                .into_iter()
                .filter(|key| !seen.contains(key))
                .map(AccountEntry::Removing),
        );
        Self {
            entries,
            active: file.active,
            notify_from_all: file.notify_from_all,
            desktop_notifications: file.desktop_notifications,
        }
    }
}

impl From<AccountRegistry> for RegistryFile {
    fn from(registry: AccountRegistry) -> Self {
        Self {
            accounts: registry.listed(),
            active: registry.active.clone(),
            notify_from_all: registry.notify_from_all,
            desktop_notifications: registry.desktop_notifications,
            pending_deletes: registry.pending(),
            signing_in: registry
                .entries
                .iter()
                .filter_map(|entry| match entry {
                    AccountEntry::SigningIn { record, back_to } => Some(SignInReturn {
                        key: record.key.clone(),
                        back_to: back_to.clone(),
                    }),
                    _ => None,
                })
                .collect(),
        }
    }
}

impl Default for AccountRegistry {
    fn default() -> Self {
        Self {
            entries: vec![AccountEntry::Listed(AccountRecord {
                key: AccountKey::primary(),
                display_name: "Primary".to_string(),
            })],
            active: Some(AccountKey::primary()),
            notify_from_all: true,
            desktop_notifications: None,
        }
    }
}

impl AccountRegistry {
    /// The accounts in the list, in order.
    fn listed(&self) -> Vec<AccountRecord> {
        self.entries
            .iter()
            .filter_map(|entry| entry.record().cloned())
            .collect()
    }

    fn listed_count(&self) -> usize {
        self.entries.iter().filter(|e| e.record().is_some()).count()
    }

    fn is_listed(&self, key: &AccountKey) -> bool {
        self.entries
            .iter()
            .any(|e| e.record().is_some_and(|r| &r.key == key))
    }

    /// Folders owed for deletion, in order.
    fn pending(&self) -> Vec<AccountKey> {
        self.entries
            .iter()
            .filter(|e| e.is_pending())
            .map(|e| e.key().clone())
            .collect()
    }

    fn is_pending(&self, key: &AccountKey) -> bool {
        self.entries
            .iter()
            .any(|e| e.is_pending() && e.key() == key)
    }

    fn record_mut(&mut self, key: &AccountKey) -> Option<&mut AccountRecord> {
        self.entries.iter_mut().find_map(|entry| match entry {
            AccountEntry::Listed(record)
            | AccountEntry::SigningIn { record, .. }
            | AccountEntry::WipeOnNextStart(record)
                if &record.key == key =>
            {
                Some(record)
            }
            _ => None,
        })
    }

    /// Point `active` at a listed account: where it is, else the first.
    fn repoint_active(&mut self) {
        let listed = self.listed();
        if self
            .active
            .as_ref()
            .is_none_or(|k| !listed.iter().any(|r| &r.key == k))
        {
            self.active = listed.first().map(|r| r.key.clone());
        }
    }

    /// Take `key` out of the list, its folder staying owed.
    fn remove_listed(&mut self, key: &AccountKey) {
        for entry in &mut self.entries {
            if entry.record().is_some_and(|r| &r.key == key) {
                *entry = AccountEntry::Removing(key.clone());
            }
        }
        self.repoint_active();
    }

    /// Owe `key`'s folder a wipe while it stays listed (or, for a key
    /// that is not known, on its own).
    fn mark_wipe(&mut self, key: &AccountKey) {
        if self.is_pending(key) {
            return;
        }
        match self
            .entries
            .iter_mut()
            .find(|e| e.record().is_some_and(|r| &r.key == key))
        {
            Some(entry) => {
                if let AccountEntry::Listed(record) | AccountEntry::SigningIn { record, .. } = entry
                {
                    *entry = AccountEntry::WipeOnNextStart(record.clone());
                }
            }
            None => self.entries.push(AccountEntry::Removing(key.clone())),
        }
    }

    /// `key`'s folder is gone: a removed account is forgotten, a listed one
    /// goes back to being just listed. Whether anything was owed.
    fn finish_pending(&mut self, key: &AccountKey) -> bool {
        if !self.is_pending(key) {
            return false;
        }
        self.entries = std::mem::take(&mut self.entries)
            .into_iter()
            .filter_map(|entry| match entry {
                AccountEntry::Removing(k) if &k == key => None,
                AccountEntry::WipeOnNextStart(record) if &record.key == key => {
                    Some(AccountEntry::Listed(record))
                }
                other => Some(other),
            })
            .collect();
        true
    }
}

fn registry_path(app_root: &Path) -> PathBuf {
    app_root.join("accounts.json")
}

/// The registry as last read from a readable file, or the default when
/// there was none, and how the file looked then. The UI asks for the active
/// account on every frame (the agent request check), and reading and
/// parsing the file each time showed in an idle profile at 60 frames a
/// second; so did trying to open a missing one, as a single-account setup
/// has no file. A write in this process, the file appearing, or any change
/// to its size or modification time, reads it again. A file
/// changed within `SETTLED` isn't kept: on a file system with coarse times
/// (1 s on HFS+, 2 s on FAT) an edit of the same length made in the same
/// tick would otherwise look unchanged.
static LOADED: std::sync::Mutex<Option<Loaded>> = std::sync::Mutex::new(None);

const SETTLED: std::time::Duration = std::time::Duration::from_secs(3);

struct Loaded {
    path: PathBuf,
    writes: u64,
    /// `None`: there was no file.
    stamp: Option<(std::time::SystemTime, u64)>,
    registry: AccountRegistry,
}

fn file_stamp(path: &Path) -> Option<(std::time::SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// Registry files whose last read failed on an existing file. A save to one
/// refuses, so the default shown for it never replaces the real list; the
/// next successful load of it clears the entry.
static UNREADABLE: std::sync::Mutex<std::collections::BTreeSet<PathBuf>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

fn note_read(path: &Path, readable: bool) {
    let mut unreadable = crate::locks::lock_or_recover(&UNREADABLE);
    if readable {
        unreadable.remove(path);
    } else {
        unreadable.insert(path.to_path_buf());
    }
}

/// Load the registry; missing or corrupt ⇒ `[primary]` (never a hard error).
fn load_registry(app_root: &Path) -> AccountRegistry {
    load_registry_via(
        app_root,
        &|from, to| std::fs::rename(from, to),
        &LOADED,
        registry_writes(),
    )
}

/// [`load_registry`] with the rename that moves a corrupt file aside, the
/// cache slot it reads and keeps, and the write count to compare with.
fn load_registry_via(
    app_root: &Path,
    rename: &dyn Fn(&Path, &Path) -> std::io::Result<()>,
    cache: &std::sync::Mutex<Option<Loaded>>,
    writes: u64,
) -> AccountRegistry {
    let path = registry_path(app_root);
    let stamp = file_stamp(&path);
    let mut loaded = crate::locks::lock_or_recover(cache);
    if let Some(last) = loaded.as_ref()
        && last.path == path
        && last.writes == writes
        && last.stamp == stamp
    {
        return last.registry.clone();
    }
    let bytes = std::fs::read(&path).ok();
    let parsed = bytes
        .as_deref()
        .map(serde_json::from_slice::<AccountRegistry>);
    let (registry, keep) = match parsed {
        Some(Ok(registry)) => {
            let settled = stamp.is_some_and(|(modified, _)| {
                modified.elapsed().is_ok_and(|elapsed| elapsed >= SETTLED)
            });
            (tidy_registry(registry), settled)
        }
        Some(Err(_)) => {
            // What the user asked to wipe is still owed: the default
            // registry carries it, saved before any client opens a folder.
            let owed = bytes
                .as_deref()
                .map(recover_pending_deletes)
                .unwrap_or_default();
            if !quarantine_registry(&path, rename) {
                // The corrupt file is still the account list: a save must
                // not replace it, and the read is kept (under the file's
                // stamp) until the file changes.
                note_read(&path, false);
                let registry = AccountRegistry::default();
                *loaded = Some(Loaded {
                    path,
                    writes,
                    stamp,
                    registry: registry.clone(),
                });
                return registry;
            }
            let mut registry = AccountRegistry::default();
            for key in &owed {
                registry.mark_wipe(key);
            }
            if !owed.is_empty()
                && let Err(err) = save_registry(app_root, &registry)
            {
                eprintln!("quill: could not keep the pending account wipes: {err}");
            }
            return registry;
        }
        // No file, before and at the read: the default is kept until one
        // appears. (A file that appeared in between was read, and isn't
        // kept under the missing file's stamp.)
        None if stamp.is_none() => (AccountRegistry::default(), true),
        None => {
            note_read(&path, false);
            return AccountRegistry::default();
        }
    };
    note_read(&path, true);
    if keep {
        *loaded = Some(Loaded {
            path,
            writes,
            stamp,
            registry: registry.clone(),
        });
    }
    registry
}

/// The `pending_deletes` of an `accounts.json` that no longer parses as a
/// whole (truncated, a stray byte): the array itself is read on its own
/// when it is still intact.
fn recover_pending_deletes(bytes: &[u8]) -> Vec<AccountKey> {
    let text = String::from_utf8_lossy(bytes);
    let Some((_, after)) = text.split_once("\"pending_deletes\"") else {
        return Vec::new();
    };
    let Some((_, array)) = after.split_once('[') else {
        return Vec::new();
    };
    let Some((array, _)) = array.split_once(']') else {
        return Vec::new();
    };
    let mut keys: Vec<AccountKey> = serde_json::from_str(&format!("[{array}]")).unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    keys.retain(|key| AccountKey::new(&key.0).is_some() && seen.insert(key.clone()));
    keys
}

fn tidy_registry(mut registry: AccountRegistry) -> AccountRegistry {
    if registry.listed_count() == 0 {
        return AccountRegistry::default();
    }
    registry.repoint_active();
    registry
}

/// Counts registry writes in this process. A reader that caches the registry
/// (`load_registry`, the Dock and Window menus) compares it to know a write
/// happened since.
static REGISTRY_WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// How many times this process has written `accounts.json`; it moves on
/// every sign-in, removal, active-account switch or setting change.
pub fn registry_writes() -> u64 {
    REGISTRY_WRITES.load(std::sync::atomic::Ordering::Acquire)
}

fn save_registry(app_root: &Path, registry: &AccountRegistry) -> std::io::Result<()> {
    let path = registry_path(app_root);
    if crate::locks::lock_or_recover(&UNREADABLE).contains(&path) {
        return Err(std::io::Error::other(
            "accounts.json could not be read; not overwriting it",
        ));
    }
    let written = write_json_atomic(&registry_path(app_root), registry);
    // After the write: a reader that saw the old count can only have read
    // the file before this write or after it, and the next one reads again.
    REGISTRY_WRITES.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    // The active account may have changed; the in-memory test flag follows.
    crate::advanced::test_environment::invalidate_active_test(app_root);
    written
}

/// Move an unreadable `accounts.json` aside as `accounts.json.corrupt-<ts>`
/// (never over an existing backup) so the account list stays recoverable
/// instead of being overwritten by the next save.
/// Whether the file was moved aside.
fn quarantine_registry(path: &Path, rename: &dyn Fn(&Path, &Path) -> std::io::Result<()>) -> bool {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let base = format!("{}.corrupt-{ts}", path.display());
    let mut backup = PathBuf::from(&base);
    for n in 1.. {
        if !backup.exists() {
            break;
        }
        backup = PathBuf::from(format!("{base}-{n}"));
    }
    match rename(path, &backup) {
        Ok(()) => {
            eprintln!(
                "quill: accounts.json is unreadable; moved it to {} and starting from defaults",
                backup.display()
            );
            true
        }
        Err(err) => {
            eprintln!("quill: accounts.json is unreadable and could not be backed up: {err}");
            false
        }
    }
}

/// All known accounts; missing or corrupt registry ⇒ `[primary]`.
pub fn list_accounts(app_root: &Path) -> Vec<AccountRecord> {
    load_registry(app_root).listed()
}

/// The account to connect at startup; persisted in the registry,
/// default `primary`.
pub fn active_account(app_root: &Path) -> AccountKey {
    load_registry(app_root)
        .active
        .unwrap_or_else(AccountKey::primary)
}

/// Held across every load, edit and save of `accounts.json` made through
/// [`update_registry`], so two writers on two threads cannot both read the
/// old list and let the second save drop the first one's change.
static REGISTRY_UPDATE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Read the registry, let `edit` change it, and save it when `edit` says
/// it did (`Ok(true)`), all under one lock. The one way to write the list.
fn update_registry<E: From<std::io::Error>>(
    app_root: &Path,
    edit: impl FnOnce(&mut AccountRegistry) -> Result<bool, E>,
) -> Result<(), E> {
    let _one_writer = crate::locks::lock_or_recover(&REGISTRY_UPDATE);
    let mut registry = load_registry(app_root);
    if edit(&mut registry)? {
        save_registry(app_root, &registry)?;
    }
    Ok(())
}

/// Persist the startup account. Errors when `key` is not in the registry.
pub fn set_active_account(app_root: &Path, key: &AccountKey) -> std::io::Result<()> {
    update_registry(app_root, |registry| {
        if !registry.is_listed(key) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("no such account: {key}"),
            ));
        }
        registry.active = Some(key.clone());
        Ok(true)
    })
}

/// Whether accounts that are not on screen show notifications (default on).
pub fn notify_from_all(app_root: &Path) -> bool {
    load_registry(app_root).notify_from_all
}

pub fn set_notify_from_all(app_root: &Path, on: bool) -> std::io::Result<()> {
    update_registry(app_root, |registry| {
        registry.notify_from_all = on;
        Ok(true)
    })
}

/// Whether OS notifications show for an account whose prefs are
/// `account`: the app's switch, every account's alike, or before it was
/// first switched, the account's own value from earlier versions.
pub fn desktop_notifications(app_root: &Path, account: &Preferences) -> bool {
    load_registry(app_root)
        .desktop_notifications
        .unwrap_or(account.desktop_notifications)
}

/// The app's switch with no account on screen to ask: on until it is
/// first switched.
pub fn app_desktop_notifications(app_root: &Path) -> bool {
    load_registry(app_root)
        .desktop_notifications
        .unwrap_or(true)
}

/// Switch OS notifications on or off for every account, the ones with no
/// client running too.
pub fn set_desktop_notifications(app_root: &Path, on: bool) -> std::io::Result<()> {
    update_registry(app_root, |registry| {
        registry.desktop_notifications = Some(on);
        Ok(true)
    })
}

/// Add an account with a collision-free key (`account-<n>`); returns the key.
pub fn add_account(app_root: &Path, display_name: &str) -> std::io::Result<AccountKey> {
    add_entry(app_root, display_name, |record, _| {
        AccountEntry::Listed(record)
    })
}

/// Add the entry `entry` makes of a new record named `display_name` under
/// a collision-free key (`account-<n>`); returns the key.
fn add_entry(
    app_root: &Path,
    display_name: &str,
    entry: impl FnOnce(AccountRecord, &AccountRegistry) -> AccountEntry,
) -> std::io::Result<AccountKey> {
    let mut added = None;
    update_registry::<std::io::Error>(app_root, |registry| {
        let mut n = 1u32;
        loop {
            // `account-<n>` is always a valid key; the error is unreachable.
            let candidate = AccountKey::new(&format!("account-{n}")).ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid account key")
            })?;
            // A key whose old folder is still to be deleted is not free yet.
            if !registry.is_listed(&candidate) && !registry.is_pending(&candidate) {
                let record = AccountRecord {
                    key: candidate.clone(),
                    display_name: display_name.to_string(),
                };
                let made = entry(record, registry);
                registry.entries.push(made);
                added = Some(candidate);
                return Ok(true);
            }
            n += 1;
        }
    })?;
    added.ok_or_else(|| std::io::Error::other("no account key was chosen"))
}

/// Give an account a new local name (the label shown in the Accounts list,
/// the Dock and tray menus). Errors when `key` is not in the registry or
/// the name is blank.
pub fn rename_account(
    app_root: &Path,
    key: &AccountKey,
    display_name: &str,
) -> std::io::Result<()> {
    let name = display_name.trim();
    if name.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "an account name cannot be empty",
        ));
    }
    update_registry(app_root, |registry| {
        let Some(record) = registry.record_mut(key) else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("no such account: {key}"),
            ));
        };
        if record.display_name == name {
            return Ok(false);
        }
        record.display_name = name.to_string();
        Ok(true)
    })
}

/// Refusing to remove the last remaining account, or deleting an account's
/// directory tree, must not panic — typed error instead.
#[derive(Debug)]
pub enum RemoveAccountError {
    /// The registry must always keep at least one account.
    LastAccount,
    Io(std::io::Error),
}

impl std::fmt::Display for RemoveAccountError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::LastAccount => write!(f, "cannot remove the last remaining account"),
            Self::Io(e) => write!(f, "failed to remove account: {e}"),
        }
    }
}

impl std::error::Error for RemoveAccountError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for RemoveAccountError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// Remove an account and delete its directory tree (`accounts/<key>`) at
/// once. Refuses to remove the last remaining account. The app uses
/// [`begin_remove_account`] instead, which waits for the account's TDLib
/// client to close before the folder goes.
pub fn remove_account(app_root: &Path, key: &AccountKey) -> Result<(), RemoveAccountError> {
    begin_remove_account(app_root, key)?;
    delete_account_folder(app_root, key)?;
    finish_pending_delete(app_root, key)?;
    Ok(())
}

/// Platform data directory, or `None` when the OS provides none. There is
/// deliberately no `./quill-data` fallback: live startup must refuse rather
/// than scatter account databases and encryption keys under whatever
/// directory the process was launched from (a broad `git add` there would
/// commit them).
pub fn safe_app_root() -> Option<PathBuf> {
    if let Some(root) = ISOLATED_APP_ROOT.get() {
        return Some(root.clone());
    }
    // Test installs of the self-updater run beside the user's own Quill with
    // their own data root. Release builds have no such switch.
    #[cfg(feature = "demo-capture")]
    if let Some(root) = std::env::var_os("QUILL_DATA_ROOT").filter(|root| !root.is_empty()) {
        return Some(PathBuf::from(root));
    }
    // Test processes (the lib's tests and, through the self dev-dependency,
    // the binary's) never see the real folder, even before any window or
    // explicit isolation: the first read or write already lands in a
    // per-process temp folder.
    #[cfg(any(test, feature = "test-support"))]
    {
        Some(crate::scratch::process_dir("quill-test-root"))
    }
    #[cfg(not(any(test, feature = "test-support")))]
    {
        real_app_root()
    }
}

/// The platform data directory. Never reached in a test process.
#[cfg_attr(any(test, feature = "test-support"), allow(dead_code))]
fn real_app_root() -> Option<PathBuf> {
    directories::ProjectDirs::from("org", "shinycake", APP_DIR_NAME)
        .map(|dirs| dirs.data_dir().to_path_buf())
}

static ISOLATED_APP_ROOT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Route every account/settings path for the rest of the process to
/// `root` instead of the user's data directory. Screenshot demos call this
/// first so fixtures start from default settings and never read or
/// overwrite the user's real preferences. Returns `false` if a root was
/// already chosen (the first one wins).
pub fn use_isolated_app_root(root: PathBuf) -> bool {
    ISOLATED_APP_ROOT.set(root).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A test process resolves the app root to a temp folder before anything
    /// else runs, with no window and no explicit isolation: the owner's data
    /// directory is never the answer.
    #[test]
    fn the_app_root_is_a_temp_folder_in_tests() {
        let root = safe_app_root().expect("an app root");
        assert!(root.starts_with(std::env::temp_dir()), "{root:?}");
        assert_ne!(Some(root), real_app_root());
    }

    #[test]
    #[cfg(debug_assertions)]
    fn a_debug_build_never_reaches_the_release_data_folder() {
        let release = directories::ProjectDirs::from("org", "shinycake", "Quill")
            .map(|dirs| dirs.data_dir().to_path_buf());
        assert!(release.is_some());
        assert_ne!(real_app_root(), release);
    }

    /// An `accounts.json` that exists but cannot be read is never replaced
    /// by the default registry on the next save.
    #[test]
    fn an_unreadable_registry_is_not_overwritten() {
        let dir = std::env::temp_dir().join(format!("quill-unreadable-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        // A directory in the file's place: it exists and fs::read fails.
        fs::create_dir_all(registry_path(&dir)).unwrap();
        assert!(add_account(&dir, "Second").is_err());
        assert!(set_notify_from_all(&dir, true).is_err());
        assert!(registry_path(&dir).is_dir());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_dir_is_not_an_existing_database() {
        let dir = std::env::temp_dir().join(format!("quill-empty-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("accounts/primary/tdlib")).unwrap();
        let paths = AccountPaths::for_root(&dir, &AccountKey::primary());
        assert!(!paths.database_exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn gitignore_backstops_account_data() {
        // The .gitignore entries are the last line of defense against a
        // broad `git add` committing live account state. If someone edits
        // them away, this fails loudly.
        let ignore =
            fs::read(format!("{}/.gitignore", env!("CARGO_MANIFEST_DIR"))).expect(".gitignore");
        let ignore = String::from_utf8(ignore).expect("utf8");
        for entry in [
            "quill-data/",
            "db-encryption.key",
            "td.binlog",
            "db.sqlite",
            "db.sqlite-wal",
            "db.sqlite-shm",
        ] {
            assert!(
                ignore.lines().any(|line| line.trim() == entry),
                ".gitignore must contain exact entry: {entry}"
            );
        }
    }
}

#[cfg(test)]
mod account_registry_tests {
    use super::*;

    fn tmp_root(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("quill-accounts-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn accounts_added_from_two_threads_are_both_kept() {
        let root = tmp_root("two-writers");
        let writers: Vec<_> = (0..8)
            .map(|n| {
                let root = root.clone();
                std::thread::spawn(move || add_account(&root, &format!("Name {n}")).is_ok())
            })
            .collect();
        for writer in writers {
            assert!(writer.join().unwrap_or(false));
        }
        let keys: std::collections::BTreeSet<_> =
            list_accounts(&root).into_iter().map(|r| r.key.0).collect();
        assert_eq!(keys.len(), 9, "primary and every added account");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_registry_falls_back_to_primary() {
        let root = tmp_root("missing");
        let accounts = list_accounts(&root);
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].key, AccountKey::primary());
        assert_eq!(active_account(&root), AccountKey::primary());
    }

    #[test]
    fn corrupt_registry_falls_back_to_primary() {
        let root = tmp_root("corrupt");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("accounts.json"), b"not json{{").unwrap();
        assert_eq!(
            list_accounts(&root),
            list_accounts(&tmp_root("missing-never-written"))
        );
        assert_eq!(active_account(&root), AccountKey::primary());
        let backups = corrupt_backups(&root);
        assert_eq!(backups.len(), 1);
        assert_eq!(std::fs::read(&backups[0]).unwrap(), b"not json{{");
        assert!(!root.join("accounts.json").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn corrupt_registry_that_cannot_be_moved_aside_is_never_overwritten() {
        let root = tmp_root("corrupt-locked");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("accounts.json"), b"not json{{").unwrap();
        let locked = |_: &Path, _: &Path| Err(std::io::Error::other("locked"));
        let renames = std::cell::Cell::new(0);
        let counting = |from: &Path, to: &Path| {
            renames.set(renames.get() + 1);
            locked(from, to)
        };
        // The test's own cache slot and write count: no other test moves them.
        let cache = std::sync::Mutex::new(None);
        assert_eq!(
            load_registry_via(&root, &counting, &cache, 0)
                .listed()
                .len(),
            1
        );
        // Read again (every frame asks): kept, not parsed and renamed again.
        let _ = load_registry_via(&root, &counting, &cache, 0);
        assert_eq!(renames.get(), 1);
        // A save refuses, so the recoverable list is not replaced.
        assert!(save_registry(&root, &AccountRegistry::default()).is_err());
        assert_eq!(
            std::fs::read(root.join("accounts.json")).unwrap(),
            b"not json{{"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn corrupt_registry_keeps_the_wipes_the_user_asked_for() {
        let root = tmp_root("corrupt-wipes");
        std::fs::create_dir_all(&root).unwrap();
        // Cut off after the pending list, as a crash mid-write leaves it.
        std::fs::write(
            root.join("accounts.json"),
            br#"{"accounts":[{"key":"primary","display_name":"P"}],"pending_deletes":["primary","account-2","../x"],"act"#,
        )
        .unwrap();
        assert_eq!(
            pending_deletes(&root),
            vec![AccountKey::primary(), AccountKey::new("account-2").unwrap()]
        );
        // Kept on disk for the next start, not only in this run.
        assert_eq!(corrupt_backups(&root).len(), 1);
        assert!(root.join("accounts.json").exists());
        assert_eq!(pending_deletes(&root).len(), 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    fn corrupt_backups(root: &Path) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = std::fs::read_dir(root)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("accounts.json.corrupt-"))
            })
            .collect();
        found.sort();
        found
    }

    #[test]
    fn truncated_registry_is_backed_up_and_never_overwrites_old_backup() {
        let root = tmp_root("truncated");
        add_account(&root, "Work").expect("add works");
        let good = std::fs::read(root.join("accounts.json")).unwrap();
        std::fs::write(root.join("accounts.json"), &good[..good.len() / 2]).unwrap();
        assert_eq!(list_accounts(&root).len(), 1);
        assert_eq!(corrupt_backups(&root).len(), 1);
        // A second corruption in the same second must keep both backups.
        std::fs::write(root.join("accounts.json"), b"{").unwrap();
        let _ = list_accounts(&root);
        let backups = corrupt_backups(&root);
        assert_eq!(backups.len(), 2);
        assert_eq!(std::fs::read(&backups[0]).unwrap(), &good[..good.len() / 2]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn atomic_write_replaces_existing_file_and_leaves_no_temp() {
        let root = tmp_root("atomic-replace");
        let path = root.join("x.json");
        write_json_atomic(&path, &vec![1, 2]).unwrap();
        write_json_atomic(&path, &vec![3]).unwrap();
        assert_eq!(
            serde_json::from_slice::<Vec<i32>>(&std::fs::read(&path).unwrap()).unwrap(),
            vec![3]
        );
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn atomic_write_failure_keeps_old_file() {
        let root = tmp_root("atomic-fail");
        let path = root.join("x.json");
        write_json_atomic(&path, &vec![1]).unwrap();
        let old = std::fs::read(&path).unwrap();
        // Fail at the rename step: the target path is now a directory.
        let blocked = root.join("blocked.json");
        std::fs::create_dir_all(blocked.join("child")).unwrap();
        assert!(write_json_atomic(&blocked, &vec![2]).is_err());
        assert_eq!(
            std::fs::read_dir(&root).unwrap().count(),
            2,
            "temp file cleaned up"
        );
        assert_eq!(std::fs::read(&path).unwrap(), old);
        // Fail at the create step: read-only directory (Unix permissions).
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&root).unwrap().permissions();
            perms.set_mode(0o555);
            std::fs::set_permissions(&root, perms.clone()).unwrap();
            let denied = write_json_atomic(&path, &vec![9]);
            perms.set_mode(0o755);
            std::fs::set_permissions(&root, perms).unwrap();
            // Root can write anywhere; only assert when the OS denied it.
            if denied.is_err() {
                assert_eq!(std::fs::read(&path).unwrap(), old);
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn add_list_remove_roundtrip() {
        let root = tmp_root("roundtrip");
        let k1 = add_account(&root, "Work").expect("add works");
        let k2 = add_account(&root, "Personal").expect("add works");
        // Collision-free keys.
        assert_ne!(k1, k2);
        assert_ne!(k1, AccountKey::primary());
        let keys: Vec<String> = list_accounts(&root)
            .iter()
            .map(|r| r.key.0.clone())
            .collect();
        assert_eq!(
            keys,
            vec!["primary".to_string(), k1.0.clone(), k2.0.clone()]
        );
        // display names survive the round-trip.
        let records = list_accounts(&root);
        let names: Vec<&str> = records.iter().map(|r| r.display_name.as_str()).collect();
        assert_eq!(names, vec!["Primary", "Work", "Personal"]);

        // Removing deletes the account's directory tree.
        let dir = root.join("accounts").join(&k2.0);
        std::fs::create_dir_all(dir.join("tdlib")).unwrap();
        remove_account(&root, &k2).expect("remove works");
        assert!(!root.join("accounts").join(&k2.0).exists());
        let keys: Vec<String> = list_accounts(&root)
            .iter()
            .map(|r| r.key.0.clone())
            .collect();
        assert_eq!(keys, vec!["primary".to_string(), k1.0.clone()]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rename_changes_only_that_accounts_name_and_survives_other_edits() {
        let root = tmp_root("rename");
        let work = add_account(&root, "Work").expect("add works");
        rename_account(&root, &work, "  Office  ").expect("rename works");
        let names: Vec<String> = list_accounts(&root)
            .into_iter()
            .map(|r| r.display_name)
            .collect();
        assert_eq!(names, vec!["Primary".to_string(), "Office".to_string()]);
        set_active_account(&root, &work).expect("set works");
        assert_eq!(
            list_accounts(&root).get(1).map(|r| r.display_name.clone()),
            Some("Office".to_string())
        );
        // A blank name or an unknown account is refused and changes nothing.
        let blank = rename_account(&root, &work, "   ").unwrap_err();
        assert_eq!(blank.kind(), std::io::ErrorKind::InvalidInput);
        let unknown = rename_account(&root, &AccountKey::new("nope").unwrap(), "X").unwrap_err();
        assert_eq!(unknown.kind(), std::io::ErrorKind::NotFound);
        assert_eq!(
            list_accounts(&root).get(1).map(|r| r.display_name.clone()),
            Some("Office".to_string())
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn remove_refuses_last_remaining_account() {
        let root = tmp_root("last");
        // Fresh registry holds only primary.
        assert!(matches!(
            remove_account(&root, &AccountKey::primary()),
            Err(RemoveAccountError::LastAccount)
        ));
        let k1 = add_account(&root, "Work").expect("add works");
        remove_account(&root, &AccountKey::primary())
            .expect("removing primary is fine while others remain");
        // Now k1 is the last one — removal is refused, no panic.
        assert!(matches!(
            remove_account(&root, &k1),
            Err(RemoveAccountError::LastAccount)
        ));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn active_account_persists_and_rejects_unknown() {
        let root = tmp_root("active");
        let k1 = add_account(&root, "Work").expect("add works");
        set_active_account(&root, &k1).expect("set works");
        assert_eq!(active_account(&root), k1);
        // Unknown key ⇒ NotFound, and the active account is unchanged.
        let err = set_active_account(&root, &AccountKey::new("nope").unwrap()).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
        assert_eq!(active_account(&root), k1);
        // Removing the active account falls back to a remaining one.
        remove_account(&root, &k1).expect("remove works");
        assert_eq!(active_account(&root), AccountKey::primary());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The registry is kept between reads; an edit made outside Quill
    /// still shows on the next one.
    #[test]
    fn a_registry_edited_on_disk_is_read_again() {
        let root = tmp_root("edited");
        let work = add_account(&root, "Work").expect("add works");
        set_active_account(&root, &work).expect("set works");
        // A file changed within `SETTLED` is never kept; age it so this
        // read keeps it.
        std::fs::File::options()
            .write(true)
            .open(root.join("accounts.json"))
            .and_then(|file| file.set_modified(std::time::SystemTime::now() - 2 * SETTLED))
            .unwrap();
        assert_eq!(active_account(&root), work);
        let edited =
            r#"{"accounts":[{"key":"primary","display_name":"Primary"}],"active":"primary"}"#;
        std::fs::write(root.join("accounts.json"), edited).unwrap();
        assert_eq!(active_account(&root), AccountKey::primary());
        assert_eq!(list_accounts(&root).len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// With no file the default is kept between reads; a file written
    /// outside Quill afterwards shows on the next one.
    #[test]
    fn a_registry_that_appears_on_disk_is_read() {
        let root = tmp_root("appears");
        std::fs::create_dir_all(&root).unwrap();
        assert_eq!(active_account(&root), AccountKey::primary());
        assert_eq!(active_account(&root), AccountKey::primary());
        let written = r#"{"accounts":[{"key":"primary","display_name":"Primary"},{"key":"account-1","display_name":"Work"}],"active":"account-1"}"#;
        std::fs::write(root.join("accounts.json"), written).unwrap();
        assert_eq!(active_account(&root), AccountKey::new("account-1").unwrap());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn every_registry_writer_moves_the_write_count() {
        // The count is process-wide and other tests write too, so each step
        // only asserts that it moved.
        let root = tmp_root("write-count");
        let mut last = registry_writes();
        let mut moved = |what: &str| {
            let now = registry_writes();
            assert!(now > last, "{what} did not move the write count");
            last = now;
        };
        let key = add_account(&root, "Work").expect("add works");
        moved("add_account");
        set_active_account(&root, &key).expect("set works");
        moved("set_active_account");
        set_notify_from_all(&root, false).expect("set works");
        moved("set_notify_from_all");
        rename_account(&root, &key, "Office").expect("rename works");
        moved("rename_account");
        mark_for_deletion(&root, std::slice::from_ref(&key)).expect("mark works");
        moved("mark_for_deletion");
        remove_account(&root, &key).expect("remove works");
        moved("remove_account");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn account_paths_are_isolated_per_account() {
        let root = PathBuf::from("/tmp/quill-accounts-test-isolation");
        let p1 = AccountPaths::for_root(&root, &AccountKey::primary());
        let p2 = AccountPaths::for_root(&root, &AccountKey::new("account-1").unwrap());
        assert!(p1.tdlib_database.ends_with("accounts/primary/tdlib"));
        assert!(p1.tdlib_files.ends_with("accounts/primary/files"));
        assert!(p2.tdlib_database.ends_with("accounts/account-1/tdlib"));
        assert_ne!(p1.tdlib_database, p2.tdlib_database);
        assert_ne!(p1.tdlib_files, p2.tdlib_files);
    }

    #[test]
    fn notify_from_all_defaults_on_and_persists_with_the_accounts() {
        let root = tmp_root("notify-all");
        assert!(notify_from_all(&root), "tdesktop default: on");
        let k1 = add_account(&root, "Work").unwrap();
        set_notify_from_all(&root, false).unwrap();
        assert!(!notify_from_all(&root));
        // Other registry edits keep the choice.
        set_active_account(&root, &k1).unwrap();
        assert!(!notify_from_all(&root));
        // A registry written before the setting existed reads as on.
        std::fs::write(
            root.join("accounts.json"),
            r#"{"accounts":[{"key":"primary","display_name":"Primary"}],"active":"primary"}"#,
        )
        .unwrap();
        assert!(notify_from_all(&root));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Desktop notifications are the app's: switched off while an account
    /// had no client running, that account reads off when it connects,
    /// whatever its own prefs file says.
    #[test]
    fn desktop_notifications_switch_reaches_an_account_with_no_client() {
        let root = tmp_root("desktop-notify");
        let key = add_account(&root, "Work").unwrap();
        let mut earlier = load_preferences(&AccountPaths::for_root(&root, &key));
        assert!(desktop_notifications(&root, &earlier), "default: on");
        earlier.desktop_notifications = false;
        assert!(
            !desktop_notifications(&root, &earlier),
            "never switched app-wide: the account's own value from before"
        );
        set_desktop_notifications(&root, false).unwrap();
        let untouched = load_preferences(&AccountPaths::for_root(&root, &key));
        assert!(
            untouched.desktop_notifications,
            "its own file still says on"
        );
        assert!(!desktop_notifications(&root, &untouched));
        set_active_account(&root, &key).unwrap();
        assert!(
            !desktop_notifications(&root, &untouched),
            "other edits keep it"
        );
        set_desktop_notifications(&root, true).unwrap();
        assert!(desktop_notifications(&root, &earlier));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// With no account on screen the menus read the app's switch, not a
    /// default.
    #[test]
    fn with_no_account_on_screen_the_app_switch_is_read() {
        let root = tmp_root("desktop-notify-app");
        assert!(app_desktop_notifications(&root), "never switched: on");
        set_desktop_notifications(&root, false).unwrap();
        assert!(!app_desktop_notifications(&root));
        set_desktop_notifications(&root, true).unwrap();
        assert!(app_desktop_notifications(&root));
        let _ = std::fs::remove_dir_all(&root);
    }
}
