//! The line layouts a launch keeps for the next one (macOS,
//! `gpui_platform_macos::line_cache`), sealed with the active account's database key.
//!
//! A layout holds its line's text: chat names and message previews. TDLib
//! keeps that text in a database encrypted with the account's key, so the
//! layouts are encrypted with a key derived from it (HKDF-SHA-256, then
//! XChaCha20-Poly1305) in `accounts/<id>/launch-lines.bin`. With a local
//! passcode the database key is wrapped by the passcode, and so are the
//! layouts. Without the key (a locked launch) they are not read or written.
#![deny(clippy::indexing_slicing)]

use crate::platform::DatabaseKey;
use crate::settings::AccountPaths;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use rand::Rng;
use sha2::Sha256;
use std::path::PathBuf;
use zeroize::Zeroizing;

const FILE: &str = "launch-lines.bin";
const MAGIC: &[u8; 4] = b"QLL1";
const NONCE_LEN: usize = 24;
const CONTEXT: &[u8] = b"quill-launch-lines-v1";
/// A sealed file larger than this is not read.
const MAX_FILE: u64 = 4 << 20;

/// Where the active account's layouts live, and the key that seals them.
pub struct LinesFile {
    path: PathBuf,
    key: Zeroizing<[u8; 32]>,
}

impl LinesFile {
    pub fn new(paths: &AccountPaths, database_key: &DatabaseKey) -> Self {
        let mut key = Zeroizing::new([0u8; 32]);
        // 32 bytes is always a valid HKDF-SHA-256 output length.
        let _ =
            Hkdf::<Sha256>::new(None, database_key.as_bytes()).expand(CONTEXT, key.as_mut_slice());
        Self {
            path: paths.root.join(FILE),
            key,
        }
    }

    /// The layouts the last launch saved, or `None` when there are none or
    /// they were sealed with another key.
    pub fn read(&self) -> Option<Vec<u8>> {
        if std::fs::metadata(&self.path).ok()?.len() > MAX_FILE {
            return None;
        }
        self.open(&std::fs::read(&self.path).ok()?)
    }

    pub fn write(&self, layouts: &[u8]) -> std::io::Result<()> {
        let sealed = self.seal(layouts).ok_or(std::io::ErrorKind::InvalidData)?;
        let partial = self.path.with_extension("partial");
        std::fs::write(&partial, sealed)?;
        std::fs::rename(&partial, &self.path)
    }

    fn cipher(&self) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new(<&Key>::from(&*self.key))
    }

    fn seal(&self, plain: &[u8]) -> Option<Vec<u8>> {
        let mut nonce = [0u8; NONCE_LEN];
        rand::rng().fill_bytes(&mut nonce);
        let body = self
            .cipher()
            .encrypt(
                <&XNonce>::from(&nonce),
                Payload {
                    msg: plain,
                    aad: CONTEXT,
                },
            )
            .ok()?;
        let mut out = Vec::with_capacity(MAGIC.len() + NONCE_LEN + body.len());
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&body);
        Some(out)
    }

    fn open(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        let rest = sealed.strip_prefix(MAGIC)?;
        let (nonce, msg) = rest.split_at_checked(NONCE_LEN)?;
        let nonce = <&XNonce>::try_from(nonce).ok()?;
        self.cipher()
            .decrypt(nonce, Payload { msg, aad: CONTEXT })
            .ok()
    }
}

/// The file this process writes its layouts to. The text system keeps one
/// set of layouts for the whole process, loaded from the first account that
/// opened, so only that account's file can take them: a second account's
/// text would land under the wrong key, and a logged-out account's would
/// outlive it.
#[cfg_attr(
    not(all(target_os = "macos", feature = "ui")),
    allow(dead_code, reason = "only the macOS line cache saves layouts")
)]
enum Slot {
    /// Nothing opened yet, or no key (a locked launch).
    Empty,
    /// Layouts are written to this file when the chat list has been drawn.
    Open(LinesFile),
    /// A second account opened before the layouts were saved: they hold
    /// both accounts' chat names, so none are written.
    Mixed,
    /// The opened account logged out or was removed: its layouts hold its
    /// chat names, so none are written.
    Forgotten,
}

#[cfg_attr(
    not(all(target_os = "macos", feature = "ui")),
    allow(dead_code, reason = "only the macOS line cache saves layouts")
)]
impl Slot {
    /// An account's connection opened. The first one's file is the one to
    /// write; the same account opening again keeps it, another account ends
    /// the writing for this launch (`Mixed`), and a forgotten one stays so.
    fn opened(&mut self, file: LinesFile) {
        *self = match std::mem::replace(self, Slot::Empty) {
            Slot::Empty => Slot::Open(file),
            Slot::Open(open) if open.path == file.path => Slot::Open(file),
            Slot::Open(_) | Slot::Mixed => Slot::Mixed,
            Slot::Forgotten => Slot::Forgotten,
        };
    }

    /// The account whose layouts sit in `path` logged out.
    fn forget(&mut self, path: &std::path::Path) {
        if matches!(self, Slot::Open(open) if open.path == path) {
            *self = Slot::Forgotten;
        }
    }

    fn file(&self) -> Option<&LinesFile> {
        match self {
            Slot::Open(file) => Some(file),
            Slot::Empty | Slot::Mixed | Slot::Forgotten => None,
        }
    }
}

static SLOT: std::sync::Mutex<Slot> = std::sync::Mutex::new(Slot::Empty);

/// The active account's database key is known (the launch's connection is
/// being prepared, on a worker): hand the text system its saved layouts,
/// and keep the file to write this launch's to.
pub fn open(paths: &AccountPaths, database_key: &DatabaseKey) {
    #[cfg(all(target_os = "macos", feature = "ui"))]
    {
        let file = LinesFile::new(paths, database_key);
        let stamp = crate::launch_prewarm::cache_stamp();
        gpui_platform_macos::line_cache::load(file.read().as_deref(), &stamp);
        crate::locks::lock_or_recover(&SLOT).opened(file);
    }
    #[cfg(not(all(target_os = "macos", feature = "ui")))]
    let _ = (paths, database_key);
}

/// `paths`' account logged out or was removed: its saved layouts go, and
/// when they are the ones this launch opened, none are written back.
pub fn forget(paths: &AccountPaths) {
    let file = paths.root.join(FILE);
    crate::locks::lock_or_recover(&SLOT).forget(&file);
    let _ = std::fs::remove_file(file);
}

/// Writes this launch's layouts, when [`open`] knew the key. Recording stops
/// either way. Call it off the main thread.
pub fn save() {
    #[cfg(all(target_os = "macos", feature = "ui"))]
    {
        let stamp = crate::launch_prewarm::cache_stamp();
        if let Some(layouts) = gpui_platform_macos::line_cache::save(&stamp)
            && let Some(file) = crate::locks::lock_or_recover(&SLOT).file()
        {
            let _ = file.write(&layouts);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("quill-lines-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn file(dir: &std::path::Path, key: u8) -> LinesFile {
        let paths = AccountPaths::for_root(dir, &crate::ids::AccountKey::primary());
        std::fs::create_dir_all(&paths.root).expect("account folder");
        LinesFile::new(
            &paths,
            &DatabaseKey::from_bytes(vec![key; 32]).expect("key"),
        )
    }

    #[test]
    fn layouts_come_back_only_with_the_same_database_key() {
        let dir = temp("key");
        let lines = file(&dir, 1);
        lines.write(b"chat names and previews").expect("written");

        let on_disk = std::fs::read(&lines.path).expect("in the account folder");
        assert!(
            !on_disk.windows(10).any(|part| part == b"chat names"),
            "the text is not on disk in the clear"
        );
        assert_eq!(
            file(&dir, 1).read().as_deref(),
            Some(&b"chat names and previews"[..])
        );
        assert_eq!(file(&dir, 2).read(), None, "another account's key");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_damaged_file_is_not_read() {
        let dir = temp("damaged");
        let lines = file(&dir, 1);
        lines.write(b"previews").expect("written");
        let mut sealed = std::fs::read(&lines.path).expect("sealed");
        if let Some(last) = sealed.last_mut() {
            *last ^= 1;
        }
        std::fs::write(&lines.path, &sealed).expect("damaged");
        assert_eq!(lines.read(), None);
        std::fs::write(&lines.path, MAGIC).expect("cut");
        assert_eq!(lines.read(), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_the_first_account_opened_is_written_and_a_second_ends_the_writing() {
        let dir = temp("slot");
        let first = file(&dir, 1);
        let again = file(&dir, 1);
        let second = LinesFile::new(
            &AccountPaths::for_root(&dir, &crate::ids::AccountKey("b".into())),
            &DatabaseKey::from_bytes(vec![2; 32]).expect("key"),
        );
        let first_path = first.path.clone();
        let mut slot = Slot::Empty;
        assert!(slot.file().is_none());
        slot.opened(first);
        slot.opened(again);
        assert_eq!(
            slot.file().map(|f| f.path.clone()),
            Some(first_path),
            "the same account opening again keeps it"
        );
        slot.opened(second);
        assert!(
            slot.file().is_none(),
            "two accounts' text is in the layouts: none is written"
        );
        slot.opened(file(&dir, 1));
        assert!(slot.file().is_none(), "it stays that way");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_logged_out_account_is_never_replaced_by_the_next_one() {
        let dir = temp("forgotten");
        let first = file(&dir, 1);
        let first_path = first.path.clone();
        let second = LinesFile::new(
            &AccountPaths::for_root(&dir, &crate::ids::AccountKey("b".into())),
            &DatabaseKey::from_bytes(vec![2; 32]).expect("key"),
        );
        let mut slot = Slot::Empty;
        slot.opened(first);
        slot.forget(&dir.join("elsewhere"));
        assert!(slot.file().is_some(), "another account's logout leaves it");
        slot.forget(&first_path);
        assert!(slot.file().is_none(), "its own logout stops the write");
        slot.opened(second);
        assert!(
            slot.file().is_none(),
            "the layouts still hold the logged-out account's text"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
