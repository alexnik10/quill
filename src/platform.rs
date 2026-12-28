//! OS credential store for the TDLib database encryption key.
//!
//! macOS uses Keychain. Linux and the *BSDs (FreeBSD, OpenBSD, NetBSD,
//! DragonFly) use a 0600 file under the account-scoped app data directory
//! (`FileSecretStore`). `MemorySecretStore` remains for unit tests only
//! and must not be the live-connect path on Linux or the BSDs.
//! A missing or locked item must never be replaced silently against an existing DB.
#![deny(clippy::indexing_slicing)]

use crate::ids::AccountKey;
use crate::locks::LockExt;
use crate::settings::AccountPaths;
use rand::Rng;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use thiserror::Error;
use zeroize::{Zeroize, ZeroizeOnDrop};

pub const KEYCHAIN_SERVICE: &str = "org.shinycake.quill";

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct DatabaseKey(Vec<u8>);

impl DatabaseKey {
    pub fn generate() -> Self {
        let mut bytes = vec![0u8; 32];
        rand::rng().fill_bytes(&mut bytes);
        Self(bytes)
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, SecretStoreError> {
        if bytes.len() != 32 {
            return Err(SecretStoreError::InvalidKey);
        }
        Ok(Self(bytes))
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn tdlib_base64(&self) -> String {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(&self.0)
    }
}

impl std::fmt::Debug for DatabaseKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DatabaseKey(<redacted>)")
    }
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum SecretStoreError {
    #[error("secret store is locked or unavailable")]
    Locked,
    #[error("secret is missing")]
    Missing,
    #[error("stored key is invalid")]
    InvalidKey,
    #[error("platform secret store error")]
    Platform,
}

pub trait SecretStore: Send + Sync {
    fn get(&self, account: &AccountKey) -> Result<Option<DatabaseKey>, SecretStoreError>;
    fn put(&self, account: &AccountKey, key: &DatabaseKey) -> Result<(), SecretStoreError>;
    fn delete(&self, account: &AccountKey) -> Result<(), SecretStoreError>;
}

impl SecretStore for Box<dyn SecretStore> {
    fn get(&self, account: &AccountKey) -> Result<Option<DatabaseKey>, SecretStoreError> {
        (**self).get(account)
    }
    fn put(&self, account: &AccountKey, key: &DatabaseKey) -> Result<(), SecretStoreError> {
        (**self).put(account, key)
    }
    fn delete(&self, account: &AccountKey) -> Result<(), SecretStoreError> {
        (**self).delete(account)
    }
}

/// In-memory store for unit tests. Not used for live connect on Linux,
/// macOS, Windows or the *BSDs.
#[derive(Clone, Default)]
pub struct MemorySecretStore {
    inner: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    pub locked: Arc<Mutex<bool>>,
}

/// Secret store that always fails: used when no safe platform data directory
/// exists, so live startup refuses instead of writing keys under the working
/// directory.
pub struct UnavailableSecretStore;

impl SecretStore for UnavailableSecretStore {
    fn get(&self, _account: &AccountKey) -> Result<Option<DatabaseKey>, SecretStoreError> {
        Err(SecretStoreError::Locked)
    }
    fn put(&self, _account: &AccountKey, _key: &DatabaseKey) -> Result<(), SecretStoreError> {
        Err(SecretStoreError::Locked)
    }
    fn delete(&self, _account: &AccountKey) -> Result<(), SecretStoreError> {
        Err(SecretStoreError::Locked)
    }
}

impl MemorySecretStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn lock(&self) {
        *self.locked.lock_or_recover() = true;
    }

    pub fn unlock(&self) {
        *self.locked.lock_or_recover() = false;
    }
}

impl SecretStore for MemorySecretStore {
    fn get(&self, account: &AccountKey) -> Result<Option<DatabaseKey>, SecretStoreError> {
        if *self.locked.lock_or_recover() {
            return Err(SecretStoreError::Locked);
        }
        let map = self.inner.lock_or_recover();
        match map.get(&account.0) {
            None => Ok(None),
            Some(bytes) => Ok(Some(DatabaseKey::from_bytes(bytes.clone())?)),
        }
    }

    fn put(&self, account: &AccountKey, key: &DatabaseKey) -> Result<(), SecretStoreError> {
        if *self.locked.lock_or_recover() {
            return Err(SecretStoreError::Locked);
        }
        self.inner
            .lock_or_recover()
            .insert(account.0.clone(), key.as_bytes().to_vec());
        Ok(())
    }

    fn delete(&self, account: &AccountKey) -> Result<(), SecretStoreError> {
        if *self.locked.lock_or_recover() {
            return Err(SecretStoreError::Locked);
        }
        self.inner.lock_or_recover().remove(&account.0);
        Ok(())
    }
}

/// Persistent file-backed store for Linux and the *BSDs (and other
/// non-Keychain hosts in tests).
///
/// Key path: `{app_root}/accounts/{account}/db-encryption.key`, mode `0600`.
/// Bytes read from disk are zeroized after copying into `DatabaseKey`.
#[derive(Clone, Debug)]
pub struct FileSecretStore {
    app_root: PathBuf,
}

impl FileSecretStore {
    pub fn new(app_root: impl Into<PathBuf>) -> Self {
        Self {
            app_root: app_root.into(),
        }
    }

    pub fn app_root(&self) -> &Path {
        &self.app_root
    }

    pub(crate) fn key_path(&self, account: &AccountKey) -> PathBuf {
        AccountPaths::for_root(&self.app_root, account)
            .root
            .join("db-encryption.key")
    }
}

impl SecretStore for FileSecretStore {
    fn get(&self, account: &AccountKey) -> Result<Option<DatabaseKey>, SecretStoreError> {
        let path = self.key_path(account);
        if !path.exists() {
            return Ok(None);
        }
        let stored = std::fs::read(&path).map_err(|_| SecretStoreError::Platform)?;
        let mut bytes = unseal_key_bytes(stored)?;
        let key = DatabaseKey::from_bytes(bytes.clone());
        bytes.zeroize();
        Ok(Some(key?))
    }

    fn put(&self, account: &AccountKey, key: &DatabaseKey) -> Result<(), SecretStoreError> {
        let path = self.key_path(account);
        let parent = path.parent().ok_or(SecretStoreError::Platform)?;
        std::fs::create_dir_all(parent).map_err(|_| SecretStoreError::Platform)?;
        let tmp = path.with_extension("key.tmp");
        let mut sealed = seal_key_bytes(key.as_bytes())?;
        let written = write_key_file_0600(&tmp, &sealed);
        sealed.zeroize();
        // The temp file holds the key: it never outlives a failed put.
        let placed = written.and_then(|()| {
            crate::fs_retry::rename_retrying(&tmp, &path, crate::fs_retry::SHORT)
                .map_err(|_| SecretStoreError::Platform)
        });
        if placed.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        placed?;
        set_mode_0600(&path)?;
        Ok(())
    }

    fn delete(&self, account: &AccountKey) -> Result<(), SecretStoreError> {
        let path = self.key_path(account);
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(SecretStoreError::Platform),
        }
    }
}

/// On-disk form of the key. Unix keeps the raw bytes in a 0600 file. Windows
/// has no 0600, so the bytes are sealed with DPAPI (`CryptProtectData`,
/// current-user scope): another user or machine can't decrypt the file.
#[cfg(not(windows))]
fn seal_key_bytes(bytes: &[u8]) -> Result<Vec<u8>, SecretStoreError> {
    Ok(bytes.to_vec())
}

#[cfg(not(windows))]
fn unseal_key_bytes(stored: Vec<u8>) -> Result<Vec<u8>, SecretStoreError> {
    Ok(stored)
}

#[cfg(windows)]
fn seal_key_bytes(bytes: &[u8]) -> Result<Vec<u8>, SecretStoreError> {
    dpapi::protect(bytes).ok_or(SecretStoreError::Platform)
}

#[cfg(windows)]
fn unseal_key_bytes(mut stored: Vec<u8>) -> Result<Vec<u8>, SecretStoreError> {
    let plain = dpapi::unprotect(&stored).ok_or(SecretStoreError::Platform);
    stored.zeroize();
    plain
}

#[cfg(windows)]
mod dpapi {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    pub(super) fn protect(plain: &[u8]) -> Option<Vec<u8>> {
        transform(plain, true)
    }

    pub(super) fn unprotect(sealed: &[u8]) -> Option<Vec<u8>> {
        transform(sealed, false)
    }

    fn transform(input: &[u8], seal: bool) -> Option<Vec<u8>> {
        let blob_in = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(input.len()).ok()?,
            pbData: input.as_ptr().cast_mut(),
        };
        let mut blob_out = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        };
        // SAFETY: `blob_in` points at `input`, which outlives the call; DPAPI
        // only reads it. On success DPAPI allocates `blob_out.pbData` with
        // LocalAlloc; it is copied out and freed with LocalFree below.
        let ok = unsafe {
            if seal {
                CryptProtectData(
                    &blob_in,
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut blob_out,
                )
            } else {
                CryptUnprotectData(
                    &blob_in,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut blob_out,
                )
            }
        };
        if ok == 0 || blob_out.pbData.is_null() {
            return None;
        }
        // SAFETY: DPAPI returned `cbData` valid bytes at `pbData`.
        let out = unsafe {
            std::slice::from_raw_parts(blob_out.pbData, blob_out.cbData as usize).to_vec()
        };
        // SAFETY: wipe and release DPAPI's LocalAlloc buffer.
        unsafe {
            std::ptr::write_bytes(blob_out.pbData, 0, blob_out.cbData as usize);
            LocalFree(blob_out.pbData.cast());
        }
        Some(out)
    }
}

fn write_key_file_0600(path: &Path, bytes: &[u8]) -> Result<(), SecretStoreError> {
    use std::io::Write;
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .map_err(|_| SecretStoreError::Platform)?;
        file.write_all(bytes)
            .map_err(|_| SecretStoreError::Platform)?;
        file.sync_all().map_err(|_| SecretStoreError::Platform)?;
    }
    #[cfg(not(unix))]
    {
        let mut file = std::fs::File::create(path).map_err(|_| SecretStoreError::Platform)?;
        file.write_all(bytes)
            .map_err(|_| SecretStoreError::Platform)?;
        file.sync_all().map_err(|_| SecretStoreError::Platform)?;
    }
    set_mode_0600(path)
}

fn set_mode_0600(path: &Path) -> Result<(), SecretStoreError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o600);
        std::fs::set_permissions(path, perms).map_err(|_| SecretStoreError::Platform)?;
    }
    let _ = path;
    Ok(())
}

pub fn account_item_name(account: &AccountKey) -> String {
    format!("db-key:{account}")
}

/// Classify a Security.framework OSStatus from `SecItemCopyMatching`.
///
/// Missing (`errSecItemNotFound`) is `Ok(None)`. User cancel / lock /
/// interaction-not-allowed is `Locked`. Other failures stay `Platform`.
pub fn classify_keychain_status(code: i32) -> Result<(), SecretStoreError> {
    match code {
        // errSecItemNotFound — caller maps this to Ok(None), not an error.
        ERR_SEC_ITEM_NOT_FOUND => Err(SecretStoreError::Missing),
        ERR_SEC_USER_CANCELED
        | ERR_SEC_AUTH_FAILED
        | ERR_SEC_INTERACTION_NOT_ALLOWED
        | ERR_SEC_NOT_AVAILABLE => Err(SecretStoreError::Locked),
        _ => Err(SecretStoreError::Platform),
    }
}

/// Map a Keychain get failure: missing vs locked vs platform.
pub fn map_keychain_get_error(code: i32) -> Result<Option<DatabaseKey>, SecretStoreError> {
    match classify_keychain_status(code) {
        Err(SecretStoreError::Missing) => Ok(None),
        Err(other) => Err(other),
        Ok(()) => Err(SecretStoreError::Platform),
    }
}

/// Map a Keychain delete failure: an item that is already gone is a
/// success; a locked or refused delete is not, or the wipe would believe the
/// database key is gone while it stays in the keychain.
pub fn map_keychain_delete_error(code: i32) -> Result<(), SecretStoreError> {
    match classify_keychain_status(code) {
        Err(SecretStoreError::Missing) | Ok(()) => Ok(()),
        Err(other) => Err(other),
    }
}

// Apple OSStatus values (Security.framework). Kept as integers so Linux tests
// can prove Locked vs Missing without linking the macOS SDK.
const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;
const ERR_SEC_USER_CANCELED: i32 = -128;
const ERR_SEC_AUTH_FAILED: i32 = -25293;
const ERR_SEC_INTERACTION_NOT_ALLOWED: i32 = -25308;
const ERR_SEC_NOT_AVAILABLE: i32 = -25291;

/// Secret store used by live connect (GPUI and `--connect-smoke`).
/// macOS Keychain; Linux and the *BSDs the file store under the app data
/// dir; Windows the same file store with the key sealed by DPAPI for the
/// current user. Memory is only for any other host.
pub fn live_secret_store() -> Box<dyn SecretStore> {
    let inner = os_secret_store();
    // A local passcode (`crate::passcode`) keeps the database keys wrapped
    // in the app data directory instead; without one this is a pass-through.
    match crate::settings::safe_app_root() {
        Some(root) => Box::new(crate::passcode::PasscodeStore::new(
            inner,
            root,
            crate::passcode::global_unlock(),
        )),
        None => inner,
    }
}

/// The platform credential store (Keychain, key file, DPAPI file).
pub fn os_secret_store() -> Box<dyn SecretStore> {
    #[cfg(target_os = "macos")]
    {
        Box::new(keychain::KeychainSecretStore)
    }
    // Linux and the *BSDs share the 0600 key file: the BSDs have no
    // first-class keyring facility (GNOME Keyring is a D-Bus service, not an
    // OS one), so the same `FileSecretStore` as Linux applies.
    #[cfg(any(
        windows,
        target_os = "linux",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    {
        // Fail closed: with no platform data directory there is no safe
        // home for the database key — every operation errors instead of
        // falling back to a committable ./quill-data.
        match crate::settings::safe_app_root() {
            Some(root) => Box::new(FileSecretStore::new(root)),
            None => Box::new(UnavailableSecretStore),
        }
    }
    #[cfg(not(any(
        target_os = "macos",
        windows,
        target_os = "linux",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    )))]
    {
        Box::new(MemorySecretStore::new())
    }
}

/// Load an existing key, or create one only when no database directory exists.
pub fn load_or_create_key<S: SecretStore + ?Sized>(
    store: &S,
    account: &AccountKey,
    database_exists: bool,
) -> Result<DatabaseKey, KeyDecision> {
    match store.get(account) {
        Ok(Some(key)) => Ok(key),
        Ok(None) if database_exists => Err(KeyDecision::MissingAgainstExistingDb),
        Ok(None) => {
            let key = DatabaseKey::generate();
            store.put(account, &key).map_err(KeyDecision::Store)?;
            Ok(key)
        }
        Err(SecretStoreError::Locked) => Err(KeyDecision::Locked),
        Err(err) => Err(KeyDecision::Store(err)),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyDecision {
    Locked,
    MissingAgainstExistingDb,
    Store(SecretStoreError),
}

#[cfg(target_os = "macos")]
pub mod keychain {
    use super::*;
    use security_framework::passwords::{
        delete_generic_password, get_generic_password, set_generic_password,
    };

    pub struct KeychainSecretStore;

    impl SecretStore for KeychainSecretStore {
        fn get(&self, account: &AccountKey) -> Result<Option<DatabaseKey>, SecretStoreError> {
            let item = account_item_name(account);
            match get_generic_password(KEYCHAIN_SERVICE, &item) {
                Ok(bytes) => Ok(Some(DatabaseKey::from_bytes(bytes)?)),
                Err(err) => map_keychain_get_error(err.code()),
            }
        }

        fn put(&self, account: &AccountKey, key: &DatabaseKey) -> Result<(), SecretStoreError> {
            let item = account_item_name(account);
            set_generic_password(KEYCHAIN_SERVICE, &item, key.as_bytes())
                .map_err(|_| SecretStoreError::Platform)
        }

        fn delete(&self, account: &AccountKey) -> Result<(), SecretStoreError> {
            let item = account_item_name(account);
            match delete_generic_password(KEYCHAIN_SERVICE, &item) {
                Ok(()) => Ok(()),
                Err(err) => map_keychain_delete_error(err.code()),
            }
        }
    }
}

/// The OS's answer to an open: true when the helper (`open`, `xdg-open`)
/// exited with success, or the shell took the target (Windows).
#[must_use]
pub enum OsOpen {
    Answered(bool),
    /// The answer comes from another thread: Windows calls the shell there,
    /// since a cold browser or a network path can take seconds, and on macOS
    /// and Linux a thread waits for the helper's exit status. A thread that
    /// ended without answering cancels the channel: nothing opened.
    Pending(futures_channel::oneshot::Receiver<bool>),
}

impl OsOpen {
    /// Whether it opened, once the OS has said.
    pub async fn opened(self) -> bool {
        match self {
            Self::Answered(opened) => opened,
            Self::Pending(answer) => answer.await.unwrap_or(false),
        }
    }
}

/// Open an `http`/`https` URL with the OS (`xdg-open` / `open`). No WebView.
///
/// The argument is passed without a shell. Non-HTTP schemes are refused so a
/// message entity cannot launch a local file or a command.
pub fn open_external_url(url: &str) -> OsOpen {
    if !crate::text::openable_http_url(url) {
        return OsOpen::Answered(false);
    }
    os_open(
        std::ffi::OsStr::new(url.trim()),
        "open a link in the browser",
    )
}

/// The `mailto:` URL for an email-address entity, or `None` when the text
/// is not a plain address (whitespace, control characters, a second `@`,
/// or characters that would add mail headers or change the URL).
pub fn mailto_url(address: &str) -> Option<String> {
    let (local, domain) = address.split_once('@')?;
    let plain = |part: &str, extra: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_alphanumeric() || extra.contains(c))
    };
    (plain(local, "._%+-") && plain(domain, ".-") && domain.contains('.'))
        .then(|| format!("mailto:{address}"))
}

/// Open the mail client on a new message to `address`.
#[allow(clippy::disallowed_methods, reason = "the definition of the door")]
pub fn open_mailto(address: &str) -> OsOpen {
    match mailto_url(address) {
        Some(url) => open_mailto_url(&url),
        None => OsOpen::Answered(false),
    }
}

/// Open the mail client on a `mailto:` URL Quill built (address, subject
/// and body already percent-encoded). Anything else is refused, like
/// [`open_external_url`] refuses what is not a web link.
pub fn open_mailto_url(url: &str) -> OsOpen {
    let plain = url
        .chars()
        .all(|ch| !ch.is_whitespace() && !ch.is_control());
    if !url.starts_with("mailto:") || !plain {
        return OsOpen::Answered(false);
    }
    os_open(std::ffi::OsStr::new(url), "open the mail client")
}

/// Open a pane of the system settings: a `x-apple.systempreferences:` URL
/// on macOS or an `ms-settings:` one on Windows. Anything else is refused.
pub fn open_system_settings(target: &str) -> OsOpen {
    let settings = ["x-apple.systempreferences:", "ms-settings:"]
        .iter()
        .any(|scheme| target.starts_with(scheme));
    let plain = target
        .chars()
        .all(|ch| !ch.is_whitespace() && !ch.is_control());
    if !settings || !plain {
        return OsOpen::Answered(false);
    }
    os_open(std::ffi::OsStr::new(target), "open System Settings")
}

/// Hand a URL or path to the OS default handler: the one door every helper
/// here goes through. Never while the agent UI driver injects input
/// (`ui_driver::guard::refuse_outside_if_injecting`): what leaves Quill
/// for the OS stays with the user, whichever link, button or file the
/// agent reached. `what` is the verb phrase the refusal names.
fn os_open(target: &std::ffi::OsStr, what: &str) -> OsOpen {
    if let Some(answer) = os_gate(what) {
        return answer;
    }
    #[cfg(any(test, feature = "test-support"))]
    test_launches::note_target(target);
    os_open_now(target)
}

/// The answer for a hand-off to the OS that must not go ahead: refused
/// while the agent injects input, or scripted by a test.
fn os_gate(what: &str) -> Option<OsOpen> {
    if crate::agent::ui_driver::guard::refuse_outside_if_injecting(what) {
        return Some(OsOpen::Answered(false));
    }
    #[cfg(any(test, feature = "test-support"))]
    if let Some(answer) = test_launches::scripted_answer() {
        return Some(answer);
    }
    None
}

/// macOS `open`, Linux `xdg-open` (argv, no shell).
#[cfg(not(windows))]
fn os_open_now(target: &std::ffi::OsStr) -> OsOpen {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut command = std::process::Command::new(program);
    command.arg(target);
    os_spawn(command)
}

/// Windows calls `ShellExecuteW` directly: `cmd /C start` would re-parse
/// `&`, `|` and `^` inside a link or file name and run whatever follows as
/// a second command.
#[cfg(all(windows, not(any(test, feature = "test-support"))))]
fn os_open_now(target: &std::ffi::OsStr) -> OsOpen {
    open_off_thread(target, shell_execute)
}

#[cfg(all(windows, any(test, not(feature = "test-support"))))]
fn shell_execute(target: &std::ffi::OsStr) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let file = wide(target);
    let verb = wide(std::ffi::OsStr::new("open"));
    // SAFETY: called once on this thread before any COM use; balanced by
    // `CoUninitialize` below when it succeeds. Shell extensions that
    // ShellExecuteW may load expect an initialized apartment.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    // SAFETY: both strings are NUL-terminated UTF-16 buffers that outlive
    // the call; null HWND, parameters and directory are allowed.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if com.is_ok() {
        // SAFETY: matches the successful `CoInitializeEx` above, on the
        // same thread.
        unsafe { CoUninitialize() };
    }
    // ShellExecuteW reports success with a value greater than 32.
    result as isize > 32
}

#[cfg(any(test, all(windows, not(feature = "test-support"))))]
fn open_off_thread(
    target: &std::ffi::OsStr,
    open: impl FnOnce(&std::ffi::OsStr) -> bool + Send + 'static,
) -> OsOpen {
    let target = target.to_os_string();
    let (answer, answered) = futures_channel::oneshot::channel();
    let thread = crate::thread_guard::spawn_guarded("os-open", move || {
        let _ = answer.send(open(&target));
    });
    match thread {
        Ok(_) => OsOpen::Pending(answered),
        Err(_) => OsOpen::Answered(false),
    }
}

#[cfg(all(windows, any(test, feature = "test-support")))]
fn os_open_now(_target: &std::ffi::OsStr) -> OsOpen {
    test_launches::note();
    OsOpen::Answered(true)
}

/// Start a helper program (`open`, `xdg-open`) without a shell. Its exit
/// status is the answer: xdg-open exits 3 or 4 with no handler, and
/// `open -R` exits 1 for a file that moved.
#[cfg(all(unix, not(any(test, feature = "test-support"))))]
fn os_spawn(mut command: std::process::Command) -> OsOpen {
    match command.spawn() {
        Ok(child) => answer_on_exit(child),
        Err(_) => OsOpen::Answered(false),
    }
}

/// `explorer /select,` exits 1 whether it showed the file or not, so on
/// Windows a helper that started is the answer.
#[cfg(all(windows, not(any(test, feature = "test-support"))))]
fn os_spawn(mut command: std::process::Command) -> OsOpen {
    match command.spawn() {
        Ok(child) => {
            crate::child_reap::wait_in_background(child);
            OsOpen::Answered(true)
        }
        Err(_) => OsOpen::Answered(false),
    }
}

#[cfg(all(not(any(unix, windows)), not(any(test, feature = "test-support"))))]
fn os_spawn(_command: std::process::Command) -> OsOpen {
    OsOpen::Answered(false)
}

/// Answers once `child` exits, with whether it exited with success. When no
/// thread can wait for it, the helper did start, so that is the answer.
#[cfg(unix)]
#[cfg_attr(all(feature = "test-support", not(test)), allow(dead_code))]
fn answer_on_exit(child: std::process::Child) -> OsOpen {
    let (answer, answered) = futures_channel::oneshot::channel();
    // The worker takes the child from here; when no thread starts, it is
    // still here to be handed to the reaper instead of dropped unwaited.
    let slot = std::sync::Arc::new(std::sync::Mutex::new(Some(child)));
    let worker = slot.clone();
    let waiter = crate::thread_guard::spawn_guarded("quill-os-open-wait", move || {
        let child = crate::locks::lock_or_recover(&worker).take();
        let success = child.is_some_and(|mut child| child.wait().is_ok_and(|s| s.success()));
        let _ = answer.send(success);
    });
    match waiter {
        Ok(_) => OsOpen::Pending(answered),
        Err(_) => {
            if let Some(child) = crate::locks::lock_or_recover(&slot).take() {
                let _ = crate::child_reap::wait_in_background(child);
            }
            OsOpen::Answered(true)
        }
    }
}

/// Test builds launch nothing: they count the attempt instead, so a test
/// can prove that nothing reached the OS ([`os_launch_attempts`]).
#[cfg(any(test, feature = "test-support"))]
fn os_spawn(_command: std::process::Command) -> OsOpen {
    test_launches::note();
    OsOpen::Answered(true)
}

#[cfg(any(test, feature = "test-support"))]
mod test_launches {
    use super::OsOpen;
    use std::cell::Cell;

    thread_local! {
        static LAUNCHES: Cell<usize> = const { Cell::new(0) };
        static NEXT_ANSWER: Cell<Option<OsOpen>> = const { Cell::new(None) };
        static LAST_TARGET: Cell<Option<String>> = const { Cell::new(None) };
    }

    pub(super) fn note_target(target: &std::ffi::OsStr) {
        LAST_TARGET.with(|last| last.set(Some(target.to_string_lossy().into_owned())));
    }

    pub(super) fn last_target() -> Option<String> {
        LAST_TARGET.with(|last| {
            let target = last.take();
            last.set(target.clone());
            target
        })
    }

    pub(super) fn script_answer(answer: OsOpen) {
        NEXT_ANSWER.with(|next| next.set(Some(answer)));
    }

    pub(super) fn scripted_answer() -> Option<OsOpen> {
        NEXT_ANSWER.with(Cell::take)
    }

    pub(super) fn note() {
        LAUNCHES.with(|count| count.set(count.get().saturating_add(1)));
    }

    pub(super) fn count() -> usize {
        LAUNCHES.with(Cell::get)
    }
}

/// Test builds only: how many times a helper here reached the OS on this
/// thread (a browser, a file's app, the file manager). Nothing is launched
/// in test builds.
#[cfg(any(test, feature = "test-support"))]
pub fn os_launch_attempts() -> usize {
    test_launches::count()
}

/// Test builds only: the last link or file this thread handed to the OS.
#[cfg(any(test, feature = "test-support"))]
pub fn os_opened_last() -> Option<String> {
    test_launches::last_target()
}

/// The next open on this thread gets `answer`.
#[cfg(any(test, feature = "test-support"))]
pub fn script_next_os_open(answer: OsOpen) {
    test_launches::script_answer(answer);
}

/// MED3: open a downloaded file with the system viewer (`xdg-open` /
/// `open`). Reuses the same OS-open mechanism as URLs, without the
/// http-scheme gate (a local path is the point here). No shell involved.
pub fn open_local_file(path: &std::path::Path) -> OsOpen {
    os_open(shell_path(path).as_os_str(), "open a file with its app")
}

/// `path` as the Windows shell reads it: without the `\\?\` prefix that
/// canonical paths carry, which `explorer /select,` does not accept. A file
/// you sent is reported under such a path.
fn shell_path(path: &std::path::Path) -> std::path::PathBuf {
    match path.to_str() {
        Some(text) if cfg!(windows) => without_verbatim_prefix(text).into(),
        _ => path.to_path_buf(),
    }
}

/// `\\?\C:\x` is `C:\x` and `\\?\UNC\host\x` is `\\host\x`. Another
/// verbatim form (a volume id) has no plain spelling and stays.
pub(crate) fn without_verbatim_prefix(path: &str) -> String {
    if let Some(share) = path.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{share}");
    }
    match path.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => rest.to_owned(),
        _ => path.to_owned(),
    }
}

/// MED3: reveal a file in the file manager — macOS `open -R` (selects the
/// file in Finder), Windows `explorer /select,`, Linux opens the parent
/// directory with `xdg-open` (no portable select-file equivalent). Never
/// while the agent UI driver injects input, like [`os_open`]. A path that
/// is gone is a failure before any helper runs: explorer exits 1 either
/// way, and xdg-open on a missing folder only says so in its status.
pub fn reveal_in_file_manager(path: &std::path::Path) -> OsOpen {
    if let Some(answer) = os_gate("reveal a file in its folder") {
        return answer;
    }
    if !path.exists() {
        return OsOpen::Answered(false);
    }
    reveal_now(path)
}

fn reveal_now(path: &std::path::Path) -> OsOpen {
    if cfg!(target_os = "macos") {
        let mut command = std::process::Command::new("open");
        command.args(["-R"]).arg(path);
        return os_spawn(command);
    }
    #[cfg(windows)]
    {
        // explorer parses `/select,"<path>"` itself (no cmd involved);
        // Windows paths can't contain `"`, so quoting the path is enough.
        use std::os::windows::process::CommandExt;
        let mut select = std::ffi::OsString::from("/select,\"");
        select.push(shell_path(path).as_os_str());
        select.push("\"");
        let mut command = std::process::Command::new("explorer");
        command.raw_arg(select);
        os_spawn(command)
    }
    #[cfg(not(windows))]
    {
        let target = path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or(path);
        let mut command = std::process::Command::new("xdg-open");
        command.arg(target);
        os_spawn(command)
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests of the doors themselves")]
mod tests {
    use super::*;
    use futures_lite::future::block_on;

    #[test]
    fn a_verbatim_windows_path_loses_its_prefix_for_the_shell() {
        let plain = without_verbatim_prefix;
        assert_eq!(plain(r"\\?\C:\Temp\a.png"), r"C:\Temp\a.png");
        assert_eq!(plain(r"\\?\UNC\nas\share\a.png"), r"\\nas\share\a.png");
        assert_eq!(plain(r"\\?\Volume{1}\a.png"), r"\\?\Volume{1}\a.png");
        assert_eq!(plain(r"C:\Temp\a.png"), r"C:\Temp\a.png");
        assert_eq!(plain("/tmp/a.png"), "/tmp/a.png");
    }

    fn pending(open: OsOpen) -> futures_channel::oneshot::Receiver<bool> {
        match open {
            OsOpen::Pending(answer) => answer,
            OsOpen::Answered(opened) => panic!("answered {opened} on the calling thread"),
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_helper_that_exits_with_an_error_did_not_open() {
        let run = |code: &str| {
            let child = std::process::Command::new("sh")
                .args(["-c", &format!("exit {code}")])
                .spawn()
                .unwrap();
            block_on(answer_on_exit(child).opened())
        };
        assert!(!run("3"), "xdg-open: no handler");
        assert!(!run("1"), "open -R: the file moved");
        assert!(run("0"));
    }

    #[test]
    fn revealing_a_path_that_is_gone_fails_before_any_helper() {
        let gone = std::env::temp_dir().join("quill-no-such-folder/at/all.txt");
        let launches = os_launch_attempts();
        assert!(!block_on(reveal_in_file_manager(&gone).opened()));
        assert_eq!(os_launch_attempts(), launches, "nothing ran");
        assert!(block_on(
            reveal_in_file_manager(&std::env::temp_dir()).opened()
        ));
        assert_eq!(os_launch_attempts(), launches + 1);
    }

    #[test]
    fn opening_runs_off_the_calling_thread_and_answers_when_it_ends() {
        let caller = std::thread::current().id();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let (seen_tx, seen) = std::sync::mpsc::channel();
        let open = open_off_thread(
            std::ffi::OsStr::new("https://example.com/a"),
            move |target| {
                seen_tx
                    .send((std::thread::current().id(), target.to_os_string()))
                    .unwrap();
                released.recv().unwrap();
                false
            },
        );
        let mut answer = pending(open);
        let (thread, target) = seen.recv().unwrap();
        assert_ne!(thread, caller);
        assert_eq!(target, "https://example.com/a");
        assert_eq!(answer.try_recv(), Ok(None), "the shell is still busy");
        release.send(()).unwrap();
        assert_eq!(block_on(answer), Ok(false));
    }

    #[test]
    fn an_opener_that_dies_cancels_the_answer() {
        let answer = pending(open_off_thread(std::ffi::OsStr::new("C:/file.pdf"), |_| {
            std::panic::resume_unwind(Box::new("the shell call died"))
        }));
        assert!(block_on(answer).is_err());
    }

    /// The real `ShellExecuteW` on a file that is not there: it answers
    /// "not opened" on the opener thread instead of claiming success.
    #[cfg(windows)]
    #[test]
    fn windows_a_failing_shell_execute_answers_not_opened() {
        let gone = crate::scratch::unique_dir("quill-shell-execute").join("missing-file.pdf");
        assert!(!gone.exists());
        assert!(!shell_execute(gone.as_os_str()));
        let answer = pending(open_off_thread(gone.as_os_str(), shell_execute));
        assert_eq!(block_on(answer), Ok(false));
    }

    #[test]
    fn mailto_accepts_plain_addresses_only() {
        assert_eq!(
            mailto_url("ann@example.com").as_deref(),
            Some("mailto:ann@example.com")
        );
        assert_eq!(
            mailto_url("a.b+c@sub.example.co").as_deref(),
            Some("mailto:a.b+c@sub.example.co")
        );
        for bad in [
            "ann@example",
            "@example.com",
            "ann@@example.com",
            "ann@example.com?bcc=x@y.z",
            "ann@exam ple.com",
            "ann@example.com\n",
            "ann@example.com#frag",
            "javascript:alert(1)",
        ] {
            assert_eq!(mailto_url(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_mail_link_reaches_the_os_only_when_it_is_one() {
        for bad in [
            "https://example.com",
            "mailto:ann@example.com\nbcc:x@y.z",
            "mailto:ann@example.com?subject=two words",
            "file:///etc/passwd",
        ] {
            let before = os_launch_attempts();
            assert!(
                matches!(open_mailto_url(bad), OsOpen::Answered(false)),
                "{bad}"
            );
            assert_eq!(os_launch_attempts(), before, "{bad}");
        }
        let before = os_launch_attempts();
        let url = crate::signin::banned_help_mailto("+1 555", "1.0", "linux");
        assert!(matches!(open_mailto_url(&url), OsOpen::Answered(true)));
        assert_eq!(os_launch_attempts(), before + 1);
    }

    #[test]
    fn does_not_mint_key_when_database_already_exists() {
        let store = MemorySecretStore::new();
        let account = AccountKey::primary();
        let err = load_or_create_key(&store, &account, true).unwrap_err();
        assert_eq!(err, KeyDecision::MissingAgainstExistingDb);
        assert!(store.get(&account).unwrap().is_none());
    }

    #[test]
    fn unavailable_store_fails_closed() {
        // With no safe platform data dir, every secret-store operation must
        // error — never fall back to writing keys under the working dir.
        let store = UnavailableSecretStore;
        let account = AccountKey::primary();
        assert!(store.get(&account).is_err());
        assert!(store.delete(&account).is_err());
        assert!(load_or_create_key(&store, &account, false).is_err());
    }

    #[test]
    fn creates_key_for_fresh_account() {
        let store = MemorySecretStore::new();
        let account = AccountKey::primary();
        let key = load_or_create_key(&store, &account, false).unwrap();
        assert_eq!(key.as_bytes().len(), 32);
        assert_eq!(
            store.get(&account).unwrap().unwrap().as_bytes(),
            key.as_bytes()
        );
    }

    #[test]
    fn locked_store_is_not_overwritten() {
        let store = MemorySecretStore::new();
        store.lock();
        let err = load_or_create_key(&store, &AccountKey::primary(), false).unwrap_err();
        assert_eq!(err, KeyDecision::Locked);
    }

    #[test]
    fn debug_redacts_key_bytes() {
        let key = DatabaseKey::generate();
        assert_eq!(format!("{key:?}"), "DatabaseKey(<redacted>)");
    }

    #[test]
    fn keychain_missing_is_not_locked() {
        assert!(matches!(map_keychain_get_error(-25300), Ok(None)));
        assert!(map_keychain_delete_error(-25300).is_ok(), "already gone");
        assert!(matches!(
            map_keychain_delete_error(-25308),
            Err(SecretStoreError::Locked)
        ));
        assert!(matches!(
            map_keychain_delete_error(-50),
            Err(SecretStoreError::Platform)
        ));
        assert_eq!(
            classify_keychain_status(-25300),
            Err(SecretStoreError::Missing)
        );
    }

    #[test]
    fn keychain_user_denial_is_locked() {
        for code in [-128, -25293, -25308, -25291] {
            assert!(
                matches!(map_keychain_get_error(code), Err(SecretStoreError::Locked)),
                "status {code}"
            );
        }
    }

    #[test]
    fn keychain_other_errors_are_platform() {
        assert!(matches!(
            map_keychain_get_error(-50),
            Err(SecretStoreError::Platform)
        ));
    }

    fn tmp_app_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "quill-file-store-{}-{}-{}",
            tag,
            std::process::id(),
            crate::clock::SystemTime::now()
                .duration_since(crate::clock::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn file_store_round_trip_survives_new_store_instance() {
        let root = tmp_app_root("roundtrip");
        let account = AccountKey::primary();
        let key = DatabaseKey::generate();
        {
            let store = FileSecretStore::new(&root);
            store.put(&account, &key).unwrap();
        }
        // Simulate process restart: new store, same app_root on disk.
        let store = FileSecretStore::new(&root);
        let loaded = store.get(&account).unwrap().expect("persisted key");
        assert_eq!(loaded.as_bytes(), key.as_bytes());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let path = root
                .join("accounts")
                .join(&account.0)
                .join("db-encryption.key");
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "key file must be owner-read/write only");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_failed_put_leaves_no_key_in_the_temp_file() {
        let root = tmp_app_root("failed-put");
        let account = AccountKey::primary();
        let store = FileSecretStore::new(&root);
        // A folder where the key file belongs makes the rename fail.
        std::fs::create_dir_all(store.key_path(&account)).unwrap();
        assert!(store.put(&account, &DatabaseKey::generate()).is_err());
        let tmp = store.key_path(&account).with_extension("key.tmp");
        assert!(!tmp.exists(), "the raw key stayed in {tmp:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn file_store_missing_against_existing_db_does_not_mint() {
        let root = tmp_app_root("missing-db");
        let account = AccountKey::primary();
        let paths = AccountPaths::for_root(&root, &account);
        std::fs::create_dir_all(&paths.tdlib_database).unwrap();
        std::fs::write(paths.tdlib_database.join("td.binlog"), b"x").unwrap();
        assert!(paths.database_exists());

        let store = FileSecretStore::new(&root);
        assert!(store.get(&account).unwrap().is_none());
        let err = load_or_create_key(&store, &account, true).unwrap_err();
        assert_eq!(err, KeyDecision::MissingAgainstExistingDb);
        assert!(store.get(&account).unwrap().is_none());
        assert!(!store.key_path(&account).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn file_store_creates_key_for_fresh_account() {
        let root = tmp_app_root("fresh");
        let account = AccountKey::primary();
        let store = FileSecretStore::new(&root);
        let key = load_or_create_key(&store, &account, false).unwrap();
        let again = FileSecretStore::new(&root)
            .get(&account)
            .unwrap()
            .expect("key on disk");
        assert_eq!(again.as_bytes(), key.as_bytes());
        let _ = std::fs::remove_dir_all(&root);
    }
}
