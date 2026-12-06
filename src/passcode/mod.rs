//! Local passcode (tdesktop `Settings::LocalPasscode`, `Window::PasscodeLockWidget`).
//!
//! Design (docs/decisions/codex-local-passcode.md):
//!
//! * The passcode itself is never stored. It is stretched with
//!   PBKDF2-HMAC-SHA512 (210 000 rounds, random 16-byte salt) into a
//!   key-encryption key (KEK).
//! * A random 32-byte *master key* is wrapped by the KEK
//!   (XChaCha20-Poly1305, AEAD tag = passcode check, so there is no separate
//!   verifier to attack). Changing the passcode re-wraps only the master key
//!   in one atomic file write.
//! * Each account's TDLib database key is wrapped by the master key and lives
//!   in `accounts/<id>/db-encryption.wrapped`. While a passcode is set the
//!   copy in the OS secret store (Keychain / key file / DPAPI file) is
//!   removed, so TDLib cannot open the database until the passcode is
//!   entered: the app starts locked, as in tdesktop.
//! * Failed attempts are rate limited with tdesktop's schedule (free for 3,
//!   then 5/10/15/20/25/30 s) and the counter survives a restart.
#![deny(clippy::indexing_slicing)]

use crate::ids::AccountKey;
use crate::locks::LockExt;
use crate::platform::{DatabaseKey, SecretStore, SecretStoreError};
use crate::settings::AccountPaths;
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use thiserror::Error;
use zeroize::{Zeroize, ZeroizeOnDrop};

/// PBKDF2-HMAC-SHA512 rounds for new passcodes (OWASP 2023 minimum for
/// SHA-512). Stored in the config so it can be raised later.
pub const KDF_ITERATIONS: u32 = 210_000;
pub const KDF_NAME: &str = "pbkdf2-hmac-sha512";
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const WRAP_MAGIC: &[u8; 4] = b"QPW1";
const MASTER_AAD: &[u8] = b"quill-passcode-master-v1";
pub const CONFIG_FILE: &str = "passcode.json";
pub const WRAPPED_KEY_FILE: &str = "db-encryption.wrapped";

/// tdesktop `Settings::autoLock` default and presets (`AutoLockBox`).
pub const DEFAULT_AUTOLOCK_SECS: u32 = 3600;
pub const AUTOLOCK_PRESETS: [u32; 4] = [60, 300, 3600, 18_000];

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum PasscodeError {
    #[error("Enter a passcode")]
    Empty,
    #[error("Passcodes are different")]
    Mismatch,
    #[error("Passcode was not changed")]
    Same,
    #[error("Wrong passcode")]
    Wrong,
    /// tdesktop `lng_flood_error`; `retry_in_ms` says how long to wait.
    #[error("Too many tries. Please try again later.")]
    Flood { retry_in_ms: u64 },
    #[error("A local passcode is already set")]
    AlreadyEnabled,
    #[error("No local passcode is set")]
    NotEnabled,
    #[error("Unlock Quill first")]
    Locked,
    #[error("The passcode data is damaged")]
    Corrupt,
    #[error("Could not access the secure key store")]
    Store(SecretStoreError),
    #[error("Could not write the passcode data")]
    Io,
}

impl From<SecretStoreError> for PasscodeError {
    fn from(err: SecretStoreError) -> Self {
        Self::Store(err)
    }
}

/// 32-byte key that wraps every account's database key. Wiped on drop.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct MasterKey([u8; 32]);

impl MasterKey {
    fn generate() -> Self {
        let mut bytes = [0u8; 32];
        rand::rng().fill_bytes(&mut bytes);
        Self(bytes)
    }

    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl std::fmt::Debug for MasterKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MasterKey(<redacted>)")
    }
}

/// Whether the master key is in memory. Process-wide for the live app
/// ([`global_unlock`]); tests build their own.
#[derive(Default)]
pub struct UnlockState {
    key: Mutex<Option<MasterKey>>,
    /// The wrong tries of this process. `passcode.json` holds them too, but
    /// a write that fails must not switch the rate limit off, so the larger
    /// count of the two applies (tdesktop keeps its count in memory only).
    tries: Mutex<BadTries>,
}

/// Wrong passcode tries in a row and when the last one was.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct BadTries {
    count: u32,
    last_ms: u64,
}

impl UnlockState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&self, key: MasterKey) {
        *self.key.lock_or_recover() = Some(key);
    }

    /// Forget the master key (locking). Dropping it zeroizes the bytes.
    pub fn clear(&self) {
        *self.key.lock_or_recover() = None;
    }

    fn bad_tries(&self) -> BadTries {
        *self.tries.lock_or_recover()
    }

    fn set_bad_tries(&self, tries: BadTries) {
        *self.tries.lock_or_recover() = tries;
    }

    pub fn is_unlocked(&self) -> bool {
        self.key.lock_or_recover().is_some()
    }

    pub fn key(&self) -> Option<MasterKey> {
        self.key.lock_or_recover().clone()
    }
}

pub fn global_unlock() -> Arc<UnlockState> {
    static STATE: OnceLock<Arc<UnlockState>> = OnceLock::new();
    STATE.get_or_init(|| Arc::new(UnlockState::new())).clone()
}

/// `passcode.json` at the app root. Holds no secret: the salt, the
/// AEAD-wrapped master key and the user's lock preferences.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PasscodeConfig {
    pub version: u32,
    pub kdf: String,
    pub iterations: u32,
    pub salt: String,
    pub wrapped_master: String,
    /// "Auto-Lock if away for" seconds.
    #[serde(default = "default_autolock")]
    pub autolock_secs: u32,
    /// "Unlock with Touch ID / system authentication" (macOS).
    #[serde(default)]
    pub system_unlock: bool,
    #[serde(default)]
    pub bad_tries: u32,
    #[serde(default)]
    pub last_try_unix_ms: u64,
}

fn default_autolock() -> u32 {
    DEFAULT_AUTOLOCK_SECS
}

fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

pub fn config_path(root: &Path) -> PathBuf {
    root.join(CONFIG_FILE)
}

pub fn wrapped_key_path(root: &Path, account: &AccountKey) -> PathBuf {
    AccountPaths::for_root(root, account)
        .root
        .join(WRAPPED_KEY_FILE)
}

pub fn is_enabled(root: &Path) -> bool {
    config_path(root).exists()
}

pub fn load_config(root: &Path) -> Option<PasscodeConfig> {
    let bytes = std::fs::read(config_path(root)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn save_config(root: &Path, config: &PasscodeConfig) -> Result<(), PasscodeError> {
    crate::settings::write_json_atomic(&config_path(root), config)
        .map_err(|_| PasscodeError::Io)?;
    restrict_file(&config_path(root));
    Ok(())
}

fn restrict_file(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    let _ = path;
}

/// PBKDF2-HMAC-SHA512 of the passcode: the key-encryption key.
fn derive_kek(passcode: &str, salt: &[u8], iterations: u32) -> MasterKey {
    let mut out = [0u8; 32];
    let mut full = [0u8; 64];
    pbkdf2::pbkdf2_hmac::<sha2::Sha512>(passcode.as_bytes(), salt, iterations.max(1), &mut full);
    out.copy_from_slice(&full[..32]);
    full.zeroize();
    MasterKey(out)
}

fn seal(key: &MasterKey, aad: &[u8], plain: &[u8]) -> Result<Vec<u8>, PasscodeError> {
    let cipher = XChaCha20Poly1305::new(<&Key>::from(key.as_bytes()));
    let mut nonce = [0u8; NONCE_LEN];
    rand::rng().fill_bytes(&mut nonce);
    let body = cipher
        .encrypt(<&XNonce>::from(&nonce), Payload { msg: plain, aad })
        .map_err(|_| PasscodeError::Corrupt)?;
    let mut out = Vec::with_capacity(WRAP_MAGIC.len() + NONCE_LEN + body.len());
    out.extend_from_slice(WRAP_MAGIC);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&body);
    Ok(out)
}

fn open(key: &MasterKey, aad: &[u8], sealed: &[u8]) -> Result<Vec<u8>, PasscodeError> {
    let header = WRAP_MAGIC.len() + NONCE_LEN;
    let (Some(magic), Some(nonce), Some(msg)) = (
        sealed.get(..WRAP_MAGIC.len()),
        sealed.get(WRAP_MAGIC.len()..header),
        sealed.get(header..),
    ) else {
        return Err(PasscodeError::Corrupt);
    };
    if sealed.len() <= header || magic != WRAP_MAGIC {
        return Err(PasscodeError::Corrupt);
    }
    let nonce = <&XNonce>::try_from(nonce).map_err(|_| PasscodeError::Corrupt)?;
    let cipher = XChaCha20Poly1305::new(<&Key>::from(key.as_bytes()));
    cipher
        .decrypt(nonce, Payload { msg, aad })
        .map_err(|_| PasscodeError::Wrong)
}

/// Wrap a database key under the master key, bound to the account id.
pub fn wrap_db_key(
    master: &MasterKey,
    account: &AccountKey,
    key: &DatabaseKey,
) -> Result<Vec<u8>, PasscodeError> {
    seal(master, account.0.as_bytes(), key.as_bytes())
}

pub fn unwrap_db_key(
    master: &MasterKey,
    account: &AccountKey,
    sealed: &[u8],
) -> Result<DatabaseKey, PasscodeError> {
    let mut plain = open(master, account.0.as_bytes(), sealed)?;
    let key = DatabaseKey::from_bytes(plain.clone()).map_err(|_| PasscodeError::Corrupt);
    plain.zeroize();
    key
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), PasscodeError> {
    use std::io::Write;
    let parent = path.parent().ok_or(PasscodeError::Io)?;
    std::fs::create_dir_all(parent).map_err(|_| PasscodeError::Io)?;
    let tmp = path.with_extension("tmp");
    {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp).map_err(|_| PasscodeError::Io)?;
        file.write_all(bytes).map_err(|_| PasscodeError::Io)?;
        file.sync_all().map_err(|_| PasscodeError::Io)?;
    }
    crate::fs_retry::rename_retrying(&tmp, path, crate::fs_retry::SHORT)
        .map_err(|_| PasscodeError::Io)?;
    restrict_file(path);
    Ok(())
}

fn read_wrapped(root: &Path, master: &MasterKey, account: &AccountKey) -> Option<DatabaseKey> {
    let sealed = std::fs::read(wrapped_key_path(root, account)).ok()?;
    unwrap_db_key(master, account, &sealed).ok()
}

fn build_config(
    passcode: &str,
    iterations: u32,
    master: &MasterKey,
    previous: Option<&PasscodeConfig>,
) -> Result<PasscodeConfig, PasscodeError> {
    let mut salt = [0u8; SALT_LEN];
    rand::rng().fill_bytes(&mut salt);
    let kek = derive_kek(passcode, &salt, iterations);
    let wrapped = seal(&kek, MASTER_AAD, master.as_bytes())?;
    Ok(PasscodeConfig {
        version: 1,
        kdf: KDF_NAME.to_string(),
        iterations,
        salt: b64().encode(salt),
        wrapped_master: b64().encode(wrapped),
        autolock_secs: previous.map_or(DEFAULT_AUTOLOCK_SECS, |p| p.autolock_secs),
        system_unlock: previous.is_some_and(|p| p.system_unlock),
        bad_tries: 0,
        last_try_unix_ms: 0,
    })
}

fn unwrap_master(config: &PasscodeConfig, passcode: &str) -> Result<MasterKey, PasscodeError> {
    if config.kdf != KDF_NAME {
        return Err(PasscodeError::Corrupt);
    }
    let salt = b64()
        .decode(&config.salt)
        .map_err(|_| PasscodeError::Corrupt)?;
    let sealed = b64()
        .decode(&config.wrapped_master)
        .map_err(|_| PasscodeError::Corrupt)?;
    let kek = derive_kek(passcode, &salt, config.iterations);
    let mut plain = open(&kek, MASTER_AAD, &sealed)?;
    let bytes: Result<[u8; 32], _> = plain.as_slice().try_into();
    plain.zeroize();
    bytes.map(MasterKey).map_err(|_| PasscodeError::Corrupt)
}

/// tdesktop `passcodeCanTry`: three free tries, then 5, 10, 15, 20, 25 and
/// finally 30 seconds between tries. Returns the wait left, if any.
pub fn retry_wait_ms(bad_tries: u32, since_last_try_ms: u64) -> Option<u64> {
    let need: u64 = match bad_tries {
        0..=2 => return None,
        3 => 5_000,
        4 => 10_000,
        5 => 15_000,
        6 => 20_000,
        7 => 25_000,
        _ => 30_000,
    };
    need.checked_sub(since_last_try_ms).filter(|left| *left > 0)
}

pub fn unix_ms_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// The wait left before the next attempt, from the persisted counter.
pub fn lock_wait_ms(root: &Path, now_unix_ms: u64) -> Option<u64> {
    let config = load_config(root)?;
    retry_wait_ms(
        config.bad_tries,
        now_unix_ms.saturating_sub(config.last_try_unix_ms),
    )
}

/// Check `passcode`, honoring and updating the persisted rate limit. On
/// success the master key goes into `state`.
pub fn unlock(
    root: &Path,
    state: &UnlockState,
    passcode: &str,
    now_unix_ms: u64,
) -> Result<MasterKey, PasscodeError> {
    let mut config = load_config(root).ok_or(PasscodeError::NotEnabled)?;
    if passcode.is_empty() {
        return Err(PasscodeError::Empty);
    }
    let kept = state.bad_tries();
    let tries = if kept.count > config.bad_tries {
        kept
    } else {
        BadTries {
            count: config.bad_tries,
            last_ms: config.last_try_unix_ms,
        }
    };
    if let Some(retry_in_ms) = retry_wait_ms(tries.count, now_unix_ms.saturating_sub(tries.last_ms))
    {
        return Err(PasscodeError::Flood { retry_in_ms });
    }
    match unwrap_master(&config, passcode) {
        Ok(master) => {
            state.set_bad_tries(BadTries::default());
            if config.bad_tries != 0 {
                config.bad_tries = 0;
                config.last_try_unix_ms = 0;
                let _ = save_config(root, &config);
            }
            state.set(master.clone());
            Ok(master)
        }
        Err(PasscodeError::Wrong) => {
            config.bad_tries = tries.count.saturating_add(1);
            config.last_try_unix_ms = now_unix_ms;
            state.set_bad_tries(BadTries {
                count: config.bad_tries,
                last_ms: now_unix_ms,
            });
            // A failed write leaves the count in `state`, which still
            // applies for the rest of this run.
            let _ = save_config(root, &config);
            Err(PasscodeError::Wrong)
        }
        Err(other) => Err(other),
    }
}

/// Unlock with a master key the platform released (Touch ID path).
pub fn unlock_with_master(
    root: &Path,
    state: &UnlockState,
    accounts: &[AccountKey],
    master: MasterKey,
) -> Result<(), PasscodeError> {
    // A stale or foreign key must not unlock: it has to open a wrapped file
    // (or, with none yet, there is nothing to prove and it is refused).
    let proves = accounts
        .iter()
        .any(|a| wrapped_key_path(root, a).exists() && read_wrapped(root, &master, a).is_some());
    if !proves {
        return Err(PasscodeError::Wrong);
    }
    state.set(master);
    Ok(())
}

/// New passcode entry rules (`lng_passcode_differ`, `lng_passcode_is_same`).
pub fn validate_new(new: &str, confirm: &str, old: Option<&str>) -> Result<(), PasscodeError> {
    if new.is_empty() {
        return Err(PasscodeError::Empty);
    }
    if new != confirm {
        return Err(PasscodeError::Mismatch);
    }
    if old == Some(new) {
        return Err(PasscodeError::Same);
    }
    Ok(())
}

/// Turn the passcode on: wrap every account's database key, then remove the
/// copies from the OS secret store. Everything is rolled back on failure, so
/// no database key is ever lost or left half-migrated.
pub fn enable(
    root: &Path,
    inner: &dyn SecretStore,
    accounts: &[AccountKey],
    passcode: &str,
    iterations: u32,
    state: &UnlockState,
) -> Result<(), PasscodeError> {
    if is_enabled(root) {
        return Err(PasscodeError::AlreadyEnabled);
    }
    if passcode.is_empty() {
        return Err(PasscodeError::Empty);
    }
    let master = MasterKey::generate();
    let config = build_config(passcode, iterations, &master, None)?;
    let mut written: Vec<AccountKey> = Vec::new();
    let mut originals: Vec<(AccountKey, DatabaseKey)> = Vec::new();
    let rollback = |written: &[AccountKey]| {
        for account in written {
            let _ = std::fs::remove_file(wrapped_key_path(root, account));
        }
        let _ = std::fs::remove_file(config_path(root));
    };
    for account in accounts {
        let key = match inner.get(account) {
            Ok(Some(key)) => key,
            Ok(None) => continue,
            Err(err) => {
                rollback(&written);
                return Err(err.into());
            }
        };
        let step = wrap_db_key(&master, account, &key).and_then(|sealed| {
            write_private(&wrapped_key_path(root, account), &sealed)?;
            // Read back before anything is removed from the secret store.
            match read_wrapped(root, &master, account) {
                Some(round) if round.as_bytes() == key.as_bytes() => Ok(()),
                _ => Err(PasscodeError::Corrupt),
            }
        });
        if let Err(err) = step {
            rollback(&written);
            let _ = std::fs::remove_file(wrapped_key_path(root, account));
            return Err(err);
        }
        written.push(account.clone());
        originals.push((account.clone(), key));
    }
    if let Err(err) = save_config(root, &config) {
        rollback(&written);
        return Err(err);
    }
    for (index, (account, _)) in originals.iter().enumerate() {
        let Err(err) = inner.delete(account) else {
            continue;
        };
        // Keys already removed from the OS store exist only as wrapped
        // copies now: put them back before the wrapped files go. Every put
        // is tried, so one failure does not strand the rest.
        let put_back: Vec<bool> = originals
            .iter()
            .take(index)
            .map(|(done, key)| inner.put(done, key).is_ok())
            .collect();
        if put_back.iter().all(|ok| *ok) {
            rollback(&written);
            return Err(err.into());
        }
        // Some key cannot be put back, so the wrapped files stay and the
        // passcode is on. Keys whose put-back worked are plain in the OS
        // store again: they leave it a second time (each has a wrapped
        // copy), and so does every key after the failure.
        for ((done, _), restored) in originals.iter().zip(&put_back) {
            if *restored {
                let _ = inner.delete(done);
            }
        }
        for (rest, _) in originals.iter().skip(index + 1) {
            let _ = inner.delete(rest);
        }
        break;
    }
    state.set(master);
    Ok(())
}

/// Change the passcode: re-wrap the master key only (one atomic write).
pub fn change(
    root: &Path,
    old: &str,
    new: &str,
    iterations: u32,
    state: &UnlockState,
    now_unix_ms: u64,
) -> Result<(), PasscodeError> {
    let config = load_config(root).ok_or(PasscodeError::NotEnabled)?;
    validate_new(new, new, Some(old))?;
    let master = unlock(root, state, old, now_unix_ms)?;
    let fresh = build_config(new, iterations, &master, Some(&config))?;
    save_config(root, &fresh)?;
    state.set(master);
    Ok(())
}

/// Turn the passcode off: put every database key back into the OS secret
/// store first, then remove the wrapped copies and the config.
pub fn disable(
    root: &Path,
    inner: &dyn SecretStore,
    accounts: &[AccountKey],
    passcode: &str,
    state: &UnlockState,
    now_unix_ms: u64,
) -> Result<(), PasscodeError> {
    let master = unlock(root, state, passcode, now_unix_ms)?;
    let mut restored: Vec<(AccountKey, DatabaseKey)> = Vec::new();
    for account in accounts {
        if !wrapped_key_path(root, account).exists() {
            continue;
        }
        let Some(key) = read_wrapped(root, &master, account) else {
            return Err(PasscodeError::Corrupt);
        };
        restored.push((account.clone(), key));
    }
    for (account, key) in &restored {
        inner.put(account, key)?;
    }
    for (account, _) in &restored {
        let _ = std::fs::remove_file(wrapped_key_path(root, account));
    }
    std::fs::remove_file(config_path(root)).map_err(|_| PasscodeError::Io)?;
    state.clear();
    Ok(())
}

pub fn set_autolock(root: &Path, secs: u32) -> Result<(), PasscodeError> {
    let mut config = load_config(root).ok_or(PasscodeError::NotEnabled)?;
    config.autolock_secs = secs.max(1);
    save_config(root, &config)
}

pub fn set_system_unlock(root: &Path, on: bool) -> Result<(), PasscodeError> {
    let mut config = load_config(root).ok_or(PasscodeError::NotEnabled)?;
    config.system_unlock = on;
    save_config(root, &config)
}

/// "Log out" on the lock screen: the master key is gone, so the databases
/// cannot be opened any more. Delete every account's local data and the
/// passcode (tdesktop does the same when the passcode is forgotten).
pub fn wipe_local_data(root: &Path, accounts: &[AccountKey], state: &UnlockState) {
    for account in accounts {
        let _ = std::fs::remove_dir_all(AccountPaths::for_root(root, account).root);
    }
    crate::advanced::test_environment::invalidate_active_test(root);
    forget_passcode(root, state);
}

/// Drop the passcode and the master key: the next start does not lock.
/// The lock-screen log out does this at once and deletes the account
/// folders once their TDLib clients have closed.
pub fn forget_passcode(root: &Path, state: &UnlockState) {
    state.clear();
    let _ = std::fs::remove_file(config_path(root));
}

/// [`SecretStore`] that keeps database keys wrapped while a passcode is
/// set, and defers to `inner` otherwise.
pub struct PasscodeStore<S> {
    inner: S,
    root: PathBuf,
    state: Arc<UnlockState>,
}

impl<S> PasscodeStore<S> {
    pub fn new(inner: S, root: impl Into<PathBuf>, state: Arc<UnlockState>) -> Self {
        Self {
            inner,
            root: root.into(),
            state,
        }
    }
}

impl<S: SecretStore> SecretStore for PasscodeStore<S> {
    fn get(&self, account: &AccountKey) -> Result<Option<DatabaseKey>, SecretStoreError> {
        if !is_enabled(&self.root) {
            return self.inner.get(account);
        }
        let path = wrapped_key_path(&self.root, account);
        if !path.exists() {
            // Not migrated (a new account on a crash-interrupted change):
            // the OS store still holds it.
            return self.inner.get(account);
        }
        let master = self.state.key().ok_or(SecretStoreError::Locked)?;
        let sealed = std::fs::read(&path).map_err(|_| SecretStoreError::Platform)?;
        unwrap_db_key(&master, account, &sealed)
            .map(Some)
            .map_err(|_| SecretStoreError::InvalidKey)
    }

    fn put(&self, account: &AccountKey, key: &DatabaseKey) -> Result<(), SecretStoreError> {
        if !is_enabled(&self.root) {
            return self.inner.put(account, key);
        }
        let master = self.state.key().ok_or(SecretStoreError::Locked)?;
        let sealed = wrap_db_key(&master, account, key).map_err(|_| SecretStoreError::Platform)?;
        write_private(&wrapped_key_path(&self.root, account), &sealed)
            .map_err(|_| SecretStoreError::Platform)
    }

    fn delete(&self, account: &AccountKey) -> Result<(), SecretStoreError> {
        let _ = std::fs::remove_file(wrapped_key_path(&self.root, account));
        self.inner.delete(account)
    }
}

/// Auto-lock decision (tdesktop `Application::checkAutoLock`): lock once the
/// user has been away for `timeout_secs`.
pub fn autolock_due(idle_ms: u64, timeout_secs: u32) -> bool {
    idle_ms >= u64::from(timeout_secs) * 1000
}

/// Milliseconds until [`autolock_due`] turns true (0 when it already is).
pub fn autolock_remaining_ms(idle_ms: u64, timeout_secs: u32) -> u64 {
    (u64::from(timeout_secs) * 1000).saturating_sub(idle_ms)
}

/// Idle time that also counts a suspend: if the poll loop was not run for
/// much longer than its period (the laptop slept), the missed time is idle
/// time too, like tdesktop's `kAutoLockTimeoutLateMs` check.
#[derive(Debug, Default)]
pub struct IdleTracker {
    last_tick_ms: Option<u64>,
    last_idle_ms: u64,
    suspended_ms: u64,
    /// How long the caller meant to sleep after the last tick: a gap up to
    /// this plus [`SUSPEND_GAP_MS`] is a normal wait, not a suspend.
    planned_ms: u64,
}

const SUSPEND_GAP_MS: u64 = 5_000;

impl IdleTracker {
    /// `now_ms` is a wall clock (it keeps running through sleep); `idle_ms`
    /// is the input idle time. Returns the effective idle time.
    pub fn effective_idle(&mut self, now_ms: u64, idle_ms: u64) -> u64 {
        if idle_ms < self.last_idle_ms {
            // Input happened since the last tick.
            self.suspended_ms = 0;
        }
        if let Some(last) = self.last_tick_ms {
            let gap = now_ms.saturating_sub(last);
            if gap > SUSPEND_GAP_MS.saturating_add(self.planned_ms) {
                // The planned sleep is already idle time on the OS clock.
                self.suspended_ms = self
                    .suspended_ms
                    .saturating_add(gap.saturating_sub(self.planned_ms));
            }
        }
        self.last_tick_ms = Some(now_ms);
        self.last_idle_ms = idle_ms;
        idle_ms.saturating_add(self.suspended_ms)
    }

    /// Say how long the caller sleeps before the next tick.
    pub fn plan_sleep(&mut self, planned_ms: u64) {
        self.planned_ms = planned_ms;
    }

    /// Forget the history, for a tick after a long pause in ticking (the
    /// timer was parked while auto-lock was off or the app was locked).
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Longest sleep between auto-lock checks. The check re-reads the OS idle
/// time, and a laptop's sleep pauses the monotonic timer, so the cap bounds
/// how late the lock can be after a resume (window activation also pokes
/// the task). 0.2 wakes a second at most.
pub const AUTOLOCK_MAX_SLEEP_MS: u64 = 5_000;
/// Shortest sleep between auto-lock checks.
pub const AUTOLOCK_MIN_SLEEP_MS: u64 = 1_000;

/// How long to sleep before the next auto-lock check, given the current
/// effective idle time: until the deadline, clamped. `None` when there is
/// nothing to time (the lock is off, or the app is locked already).
pub fn autolock_sleep_ms(
    enabled: bool,
    locked: bool,
    timeout_secs: u32,
    effective_idle_ms: u64,
) -> Option<u64> {
    if !enabled || locked || timeout_secs == 0 {
        return None;
    }
    Some(
        autolock_remaining_ms(effective_idle_ms, timeout_secs)
            .clamp(AUTOLOCK_MIN_SLEEP_MS, AUTOLOCK_MAX_SLEEP_MS),
    )
}

/// Parse the custom "HH:MM" auto-lock time of tdesktop's box.
pub fn parse_hhmm(text: &str) -> Option<u32> {
    let (h, m) = text.trim().split_once(':')?;
    let hours: u32 = h.trim().parse().ok()?;
    let minutes: u32 = m.trim().parse().ok()?;
    if minutes >= 60 || hours > 99 {
        return None;
    }
    let secs = hours * 3600 + minutes * 60;
    (secs > 0).then_some(secs)
}

/// "1 min", "5 min", "1 h", "5 h", else "Hh Mm" (tdesktop `lng_minutes` /
/// `lng_hours` / `lng_passcode_autolock_hours_minutes`).
pub fn autolock_label(secs: u32) -> String {
    let hours = secs / 3600;
    let minutes = (secs % 3600) / 60;
    match (hours, minutes) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h}h {m}m"),
    }
}

/// OS-wide idle time (time since the last keyboard or mouse input anywhere
/// on the desktop) where the platform exposes it without extra
/// dependencies: macOS (CoreGraphics) and Windows (`GetLastInputInfo`).
/// On Linux and the *BSDs a sampler probes GNOME's idle monitor, the KDE
/// screensaver service and (X11 sessions only) MIT-SCREEN-SAVER, see `idle.rs`; `None`
/// when none answers (for example wlroots compositors), so callers fall back to in-window input ("inactive" instead of
/// "away").
pub fn os_idle_ms() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        #[link(name = "CoreGraphics", kind = "framework")]
        unsafe extern "C" {
            fn CGEventSourceSecondsSinceLastEventType(state_id: i32, event_type: u32) -> f64;
        }
        // kCGEventSourceStateCombinedSessionState, kCGAnyInputEventType.
        // SAFETY: plain C call with value arguments and no pointers.
        let secs = unsafe { CGEventSourceSecondsSinceLastEventType(0, u32::MAX) };
        if secs.is_finite() && secs >= 0.0 {
            return Some((secs * 1000.0) as u64);
        }
        None
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::GetTickCount;
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
        let mut info = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        // SAFETY: `info` is a properly sized, writable LASTINPUTINFO.
        let ok = unsafe { GetLastInputInfo(&mut info) };
        if ok == 0 {
            return None;
        }
        // SAFETY: no arguments.
        let now = unsafe { GetTickCount() };
        Some(u64::from(now.wrapping_sub(info.dwTime)))
    }
    #[cfg(any(
        target_os = "linux",
        target_os = "freebsd",
    ))]
    {
        linux_idle_ms()
    }
    #[cfg(not(any(
        target_os = "macos",
        windows,
        target_os = "linux",
        target_os = "freebsd",
    )))]
    {
        None
    }
}

#[cfg(any(
    target_os = "linux",
    target_os = "freebsd",
    test
))]
mod idle;
#[cfg(test)]
use idle::{
    IDLE_ARMED_GRACE_MS, IDLE_RETRY_FIRST_MS, IDLE_RETRY_MAX_MS, IdleBackend, IdleCache,
    SessionEnv, candidate_backends, idle_sampling_wanted, select_backend,
};
#[cfg(any(
    target_os = "linux",
    target_os = "freebsd",
))]
use idle::{linux_idle_known, linux_idle_ms};

/// Whether OS idle time is currently known, without starting any sampling
/// (for render paths). Equivalent to `os_idle_ms().is_some()` elsewhere.
pub fn os_idle_known() -> bool {
    #[cfg(any(
        target_os = "linux",
        target_os = "freebsd",
    ))]
    {
        linux_idle_known()
    }
    #[cfg(not(any(
        target_os = "linux",
        target_os = "freebsd",
    )))]
    {
        os_idle_ms().is_some()
    }
}

#[cfg(test)]
mod tests;
