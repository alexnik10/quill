//! Path sandbox: display only under allowed roots; send only via explicit user pick.
#![deny(clippy::indexing_slicing)]

mod own_originals;
pub(crate) use own_originals::{allow_own_original, forget_own_original};

use crate::locks::{LockExt, RwLockExt};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, RwLock};

/// Canonicalize `candidate` and return it only if it is an existing file under an allowed root.
///
/// Roots may be directories (`tdlib_files`, demo fixtures) or an explicit file allowlist.
/// The originals of files you sent are allowed too (`own_originals`).
/// Symlinks that resolve outside a root are rejected.
///
/// Renders ask for every visible image's path each frame, so verdicts are
/// memoized for [`VERDICT_TTL`] (a symlink swapped in afterwards is caught
/// on the next check) and root canonicalizations for the process.
pub fn sandboxed_display_path(candidate: &str, allowed_roots: &[PathBuf]) -> Option<PathBuf> {
    if candidate.is_empty() {
        return None;
    }
    let roots = roots_key(allowed_roots);
    let now = crate::clock::Instant::now();
    if let Some(verdict) = VERDICTS
        .lock_or_recover()
        .get(candidate)
        .and_then(|variants| variants.iter().find(|v| v.roots == roots))
        .filter(|v| now.duration_since(v.at) < v.ttl)
    {
        return verdict.path.clone();
    }
    let generation = SWEEP_GENERATION.load(Ordering::Acquire);
    let verdict = sandboxed_display_path_uncached(candidate, allowed_roots);
    // A plain file (final component not a symlink) that passed stays valid
    // for the long TTL: scrolling the chat list asks for thousands of
    // paths and each fresh check is a realpath walk. Anything else (a
    // symlink, a miss) is re-checked after a second.
    let ttl = if verdict.is_some()
        && is_plain_file(Path::new(candidate))
        // An original can be replaced by a link at any time.
        && !own_originals::is_listed(candidate)
    {
        VERDICT_TTL_PLAIN
    } else {
        VERDICT_TTL
    };
    remember_verdict(candidate, roots, generation, verdict.clone(), ttl);
    verdict
}

/// Counts the sweeps that cleared [`VERDICTS`]. A check that began before a
/// sweep looked at files the sweep may have removed, so its verdict is not
/// kept (a 60 s "plain file" verdict for a file that is gone).
static SWEEP_GENERATION: AtomicU64 = AtomicU64::new(0);

/// Keeps a verdict, unless a sweep cleared the memo since `generation`.
fn remember_verdict(
    candidate: &str,
    roots: u64,
    generation: u64,
    path: Option<PathBuf>,
    ttl: std::time::Duration,
) {
    let now = crate::clock::Instant::now();
    let mut cache = VERDICTS.lock_or_recover();
    if SWEEP_GENERATION.load(Ordering::Acquire) != generation {
        return;
    }
    make_room(&mut cache, now);
    let variants = cache.entry(candidate.to_owned()).or_default();
    variants.retain(|v| v.roots != roots);
    variants.push(Verdict {
        roots,
        at: now,
        path,
        ttl,
    });
}

const VERDICT_TTL: std::time::Duration = std::time::Duration::from_secs(1);
const VERDICT_TTL_PLAIN: std::time::Duration = std::time::Duration::from_secs(60);

#[cfg(target_arch = "wasm32")]
fn is_plain_file(_: &Path) -> bool {
    true
}

#[cfg(not(target_arch = "wasm32"))]
fn is_plain_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file())
}

/// Forget the memoized verdicts for `candidate`: its file was (re)written
/// or finished downloading (TDLib `updateFile`), so the next display check
/// looks at the disk again.
pub fn invalidate_display_path(candidate: &str) {
    VERDICTS.lock_or_recover().remove(candidate);
}
const VERDICT_CAP: usize = 8192;

/// Keep the memo below [`VERDICT_CAP`] after one more insert: drop expired
/// entries first, then evict oldest-first until a slot is free.
fn make_room(cache: &mut VerdictCache, now: crate::clock::Instant) {
    if cache.len() < VERDICT_CAP {
        return;
    }
    cache.retain(|_, variants| {
        variants.retain(|v| now.duration_since(v.at) < v.ttl);
        !variants.is_empty()
    });
    if cache.len() < VERDICT_CAP {
        return;
    }
    let excess = cache.len() + 1 - VERDICT_CAP;
    let mut ages: Vec<_> = cache
        .iter()
        .filter_map(|(k, variants)| Some((variants.iter().map(|v| v.at).max()?, k.clone())))
        .collect();
    ages.sort_by_key(|(at, _)| *at);
    for (_, key) in ages.into_iter().take(excess) {
        cache.remove(&key);
    }
}

/// One display check of a path against one set of roots.
struct Verdict {
    roots: u64,
    at: crate::clock::Instant,
    path: Option<PathBuf>,
    ttl: std::time::Duration,
}

/// Verdicts by path, one per set of roots it was checked against, so a
/// lookup borrows the path and an invalidation is one remove.
type VerdictCache = HashMap<String, Vec<Verdict>>;
static VERDICTS: LazyLock<Mutex<VerdictCache>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static CANONICAL_ROOTS: LazyLock<Mutex<HashMap<PathBuf, PathBuf>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn roots_key(roots: &[PathBuf]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    roots.hash(&mut hasher);
    hasher.finish()
}

#[cfg(not(target_arch = "wasm32"))]
fn canonical_root(root: &Path) -> Option<PathBuf> {
    if let Some(canon) = CANONICAL_ROOTS.lock_or_recover().get(root) {
        return Some(canon.clone());
    }
    let canon = std::fs::canonicalize(root).ok()?;
    CANONICAL_ROOTS
        .lock_or_recover()
        .insert(root.to_path_buf(), canon.clone());
    Some(canon)
}

#[cfg(target_arch = "wasm32")]
fn sandboxed_display_path_uncached(candidate: &str, allowed_roots: &[PathBuf]) -> Option<PathBuf> {
    let path = Path::new(candidate);
    if path
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return None;
    }
    allowed_roots
        .iter()
        .any(|root| path == root || path.starts_with(root))
        .then(|| path.to_path_buf())
}

#[cfg(not(target_arch = "wasm32"))]
fn sandboxed_display_path_uncached(candidate: &str, allowed_roots: &[PathBuf]) -> Option<PathBuf> {
    let file = canonical_file(Path::new(candidate))?;
    if own_originals::is_own_original(candidate, &file) {
        return Some(file);
    }
    for root in allowed_roots {
        let Some(root_canon) = canonical_root(root) else {
            continue;
        };
        if file == root_canon || file.starts_with(&root_canon) {
            return Some(file);
        }
    }
    None
}

static ENSURED_DIRS: LazyLock<Mutex<HashSet<PathBuf>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

/// [`secure_create_dir`] once per process (and again after
/// [`sweep_media_caches`] removes the caches). Render paths call this for
/// the frame-cache roots every frame.
pub fn ensure_private_dir(path: &Path) {
    if ENSURED_DIRS.lock_or_recover().contains(path) {
        // The OS temp cleaner may have removed it since: one `lstat`, and
        // the directory is made again.
        if std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir()) {
            return;
        }
        ENSURED_DIRS.lock_or_recover().remove(path);
    }
    if secure_create_dir(path).is_ok() {
        ENSURED_DIRS.lock_or_recover().insert(path.to_path_buf());
    }
}

/// Validate a path the user explicitly picked for sending.
///
/// Returns the canonical file path, or `None` if missing / not a file.
/// Callers must invoke this only from an explicit attach action — never from
/// untrusted TDLib JSON `local.path` values when building `sendMessage`.
pub fn pick_send_path(candidate: &Path) -> Option<PathBuf> {
    canonical_file(candidate)
}

/// True when `path` equals a previously picked canonical send path.
///
/// Send builders should only embed paths that pass this check against the
/// attachment frozen at composer submit (not arbitrary strings from JSON).
pub fn is_explicit_send_path(path: &Path, picked: &Path) -> bool {
    let Some(candidate) = canonical_file(path) else {
        return false;
    };
    let Ok(picked_canon) = std::fs::canonicalize(picked) else {
        return false;
    };
    candidate == picked_canon && picked_canon.is_file()
}

fn canonical_file(path: &Path) -> Option<PathBuf> {
    let canon = std::fs::canonicalize(path).ok()?;
    canon.is_file().then_some(canon)
}

/// Account scope for private media caches: the account on screen, which is
/// where every scratch producer (a webm sticker, a recording, a dropped
/// archive, a thumbnail) is driven from. Default is "primary". A producer
/// that works off the UI thread reads [`media_cache_base`] before it hands
/// the job over and carries the path, so a switch while it runs does not
/// move its files to the next account's folder.
static MEDIA_CACHE_SCOPE: RwLock<Option<String>> = RwLock::new(None);

/// Make `account` the scope used by [`media_cache_base`]. Called each time
/// a client takes the screen, so an account that is switched to (or comes
/// forward from the background) has its own scratch folder, not the first
/// account's. A background account's connect never sets it.
pub fn set_media_cache_scope(account: &crate::ids::AccountKey) {
    *MEDIA_CACHE_SCOPE.write_or_recover() = Some(account.0.clone());
}

fn media_cache_scope() -> String {
    // A read that never initializes: a startup sweep must not decide the
    // scope before an account is on screen.
    MEDIA_CACHE_SCOPE
        .read_or_recover()
        .clone()
        .unwrap_or_else(|| "primary".to_owned())
}

/// Account-scoped base for decrypted media scratch (GIF/video/viewer frames,
/// video-note thumbnails): `{temp}/quill-media-cache/{account}`. Create with
/// [`secure_create_dir`] — never world-readable, never through a symlink.
pub fn media_cache_base() -> PathBuf {
    media_cache_base_of(&media_cache_scope())
}

/// The scratch base of the account named `scope` (an [`AccountKey`] string),
/// whichever account is on screen.
///
/// [`AccountKey`]: crate::ids::AccountKey
fn media_cache_base_of(scope: &str) -> PathBuf {
    cache_temp_dir().join("quill-media-cache").join(scope)
}

// Unit-test sweeps must not remove media owned by a live app or UI demo.
pub(crate) fn cache_temp_dir() -> PathBuf {
    #[cfg(any(test, feature = "test-support"))]
    {
        crate::scratch::process_dir("quill-test-cache")
    }
    #[cfg(not(any(test, feature = "test-support")))]
    {
        #[cfg(target_arch = "wasm32")]
        {
            PathBuf::from("/wasm-tmp")
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            // Render paths resolve cache roots every frame; read `TMPDIR` once.
            static TEMP: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
            TEMP.get_or_init(std::env::temp_dir).clone()
        }
    }
}

/// Tests that create or delete `{temp}/quill-media-cache` must hold this for
/// the whole test: a test that sweeps the account base asserts it is gone
/// afterwards, and a parallel test recreating a cache root under that base
/// (`gif-frames`, used by webm stickers) makes the assertion flake.
#[cfg(test)]
pub(crate) fn lock_shared_media_cache() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock_or_recover()
}

/// Remove every account's media cache plus the legacy pre-fix layouts
/// (world-readable). Startup sweep, logout, media expiry. Best-effort; the
/// directories are regenerable scratch. Sweeps the whole parent without
/// reading the account scope, so a startup sweep can never poison it.
pub fn sweep_media_caches() {
    let _ = sweep_media_caches_now();
}

/// [`sweep_media_caches`], returning the thread that deletes the
/// tombstones, for a caller that waits for it.
fn sweep_media_caches_now() -> Option<std::thread::JoinHandle<Option<()>>> {
    // Cached directory and canonicalization facts no longer hold.
    ENSURED_DIRS.lock_or_recover().clear();
    CANONICAL_ROOTS.lock_or_recover().clear();
    {
        let mut verdicts = VERDICTS.lock_or_recover();
        SWEEP_GENERATION.fetch_add(1, Ordering::AcqRel);
        verdicts.clear();
    }
    let temp = cache_temp_dir();
    let mut tombs = Vec::new();
    for name in [
        "quill-media-cache",
        "quill-gif-frames",
        "quill-video-frames",
        "quill-viewer-frames",
        "quill-video-note-thumbs",
    ] {
        if let Some(tomb) = tombstone(&temp, name) {
            tombs.push(tomb);
        }
    }
    // The directories can hold thousands of files: delete them off the
    // calling thread (the startup sweep runs before the window opens).
    // Leftovers of an interrupted run are picked up too.
    crate::thread_guard::spawn_guarded("quill-cache-sweep", move || {
        for tomb in tombs {
            let _ = std::fs::remove_dir_all(tomb);
        }
        remove_stale_tombstones(&temp);
    })
    .ok()
}

/// Remove only `account`'s media scratch
/// (`{temp}/quill-media-cache/{account}`), as its log-out does: another
/// signed-in account's frames and recordings stay where they are. The
/// memos about paths under it are forgotten; the others keep theirs.
pub fn sweep_account_media_cache(account: &crate::ids::AccountKey) {
    let _ = sweep_account_media_cache_now(account);
}

fn sweep_account_media_cache_now(
    account: &crate::ids::AccountKey,
) -> Option<std::thread::JoinHandle<Option<()>>> {
    let base = media_cache_base_of(&account.0);
    ENSURED_DIRS
        .lock_or_recover()
        .retain(|path| !path.starts_with(&base));
    CANONICAL_ROOTS
        .lock_or_recover()
        .retain(|root, _| !root.starts_with(&base));
    {
        let mut verdicts = VERDICTS.lock_or_recover();
        SWEEP_GENERATION.fetch_add(1, Ordering::AcqRel);
        verdicts.retain(|path, _| !Path::new(path).starts_with(&base));
    }
    let temp = cache_temp_dir();
    let tomb = tombstone_dir(&temp, &base, "quill-account-cache")?;
    crate::thread_guard::spawn_guarded("quill-cache-sweep", move || {
        let _ = std::fs::remove_dir_all(tomb);
    })
    .ok()
}

const TOMB_MARK: &str = ".tomb-";

/// Move `{temp}/{name}` out of the way with one rename so it is gone from
/// its real path at once. Returns the new path to delete later. When the
/// rename fails the directory is removed in place instead (still gone on
/// return); `None` when there was nothing to remove.
fn tombstone(temp: &Path, name: &str) -> Option<PathBuf> {
    tombstone_dir(temp, &temp.join(name), name)
}

/// [`tombstone`] for any `dir`; the tombstone sits in `temp` named after
/// `name`, where a later run finds it if this one is killed.
fn tombstone_dir(temp: &Path, dir: &Path, name: &str) -> Option<PathBuf> {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir = dir.to_path_buf();
    if std::fs::symlink_metadata(&dir).is_err() {
        return None;
    }
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tomb = temp.join(format!("{name}{TOMB_MARK}{}-{seq}", std::process::id()));
    if std::fs::rename(&dir, &tomb).is_ok() {
        Some(tomb)
    } else {
        let _ = std::fs::remove_dir_all(&dir);
        None
    }
}

/// Delete tombstones an earlier run left behind (killed mid-delete).
fn remove_stale_tombstones(temp: &Path) {
    let Ok(entries) = std::fs::read_dir(temp) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("quill-") && name.contains(TOMB_MARK) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Create a private directory: mode 0700 on unix, repairing pre-existing
/// directories that are too permissive. Only manages components strictly
/// below the temp dir; each is checked with `symlink_metadata` so a planted
/// symlink is removed, never followed. Rejects paths outside the temp dir.
#[cfg(target_arch = "wasm32")]
pub fn secure_create_dir(_path: &Path) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "no filesystem on wasm32",
    ))
}

#[cfg(not(target_arch = "wasm32"))]
pub fn secure_create_dir(path: &Path) -> std::io::Result<()> {
    let temp = std::env::temp_dir();
    let rel = path.strip_prefix(&temp).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "media cache must live under the temp dir",
        )
    })?;
    let mut cur = temp;
    for component in rel.components() {
        // Only plain names are allowed: `..`/prefixes/root would resolve
        // outside the cache tree via `symlink_metadata`'s `..` handling.
        if !matches!(component, std::path::Component::Normal(_)) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "media cache path must be plain components",
            ));
        }
        cur.push(component);
        match std::fs::symlink_metadata(&cur) {
            Ok(meta) if meta.file_type().is_symlink() => {
                std::fs::remove_file(&cur)?;
                std::fs::create_dir(&cur)?;
            }
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    "media cache path occupied by non-directory",
                ));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                std::fs::create_dir(&cur)?;
            }
            Err(e) => return Err(e),
        }
        restrict_dir(&cur)?;
    }
    Ok(())
}

#[cfg(unix)]
fn restrict_dir(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
fn restrict_dir(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Owner-only file permissions for decrypted media (defense in depth; the
/// 0700 parent directory is the real barrier). No-op off unix.
pub fn restrict_file(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    let _ = path;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::{SystemTime, UNIX_EPOCH};
    use std::fs;

    /// Sweep 03-070: the scope follows the account put on screen, so a
    /// second account's scratch is not under the first one's folder.
    #[test]
    fn the_media_cache_scope_follows_the_account_on_screen() {
        let _guard = lock_shared_media_cache();
        let (a, b) = (
            crate::ids::AccountKey("scope-a".into()),
            crate::ids::AccountKey("scope-b".into()),
        );
        set_media_cache_scope(&a);
        assert!(media_cache_base().ends_with("quill-media-cache/scope-a"));
        set_media_cache_scope(&b);
        assert!(media_cache_base().ends_with("quill-media-cache/scope-b"));
        set_media_cache_scope(&crate::ids::AccountKey::primary());
    }

    /// Sweep 03-071: a log-out clears its own account's scratch only.
    #[test]
    fn an_account_sweep_leaves_the_other_accounts_scratch() {
        let _guard = lock_shared_media_cache();
        let (a, b) = (
            crate::ids::AccountKey("sweep-a".into()),
            crate::ids::AccountKey("sweep-b".into()),
        );
        set_media_cache_scope(&b);
        let kept = media_cache_base().join("gif-frames");
        fs::create_dir_all(&kept).unwrap();
        set_media_cache_scope(&a);
        let gone = media_cache_base().join("gif-frames");
        fs::create_dir_all(&gone).unwrap();
        // The account that logs out is named, not read from the screen: b is
        // on screen here and a's scratch still goes.
        set_media_cache_scope(&b);
        sweep_account_media_cache(&a);
        assert!(!gone.exists(), "the logged-out account's scratch is gone");
        assert!(kept.exists(), "the other account's scratch stays");
        sweep_account_media_cache(&b);
        set_media_cache_scope(&crate::ids::AccountKey::primary());
    }

    /// Sweep 03-072: a directory the OS removed is made again.
    #[test]
    fn a_remembered_dir_that_was_removed_is_created_again() {
        let _guard = lock_shared_media_cache();
        let dir = media_cache_base().join("ensure-again");
        ensure_private_dir(&dir);
        assert!(dir.is_dir());
        fs::remove_dir_all(&dir).unwrap();
        ensure_private_dir(&dir);
        assert!(dir.is_dir(), "not 'done' for good");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn verdict_cache_hard_cap_evicts_oldest_first() {
        let base = crate::clock::Instant::now();
        let mut cache = VerdictCache::new();
        let verdict = |at| {
            vec![Verdict {
                roots: 1,
                at,
                path: None,
                ttl: VERDICT_TTL,
            }]
        };
        for i in 0..VERDICT_CAP {
            // All fresh (inside the TTL), so only the cap can evict; entry 0 is oldest.
            let at = base + std::time::Duration::from_micros(i as u64);
            cache.insert(format!("p{i}"), verdict(at));
        }
        let now = base + std::time::Duration::from_millis(500);
        make_room(&mut cache, now);
        assert_eq!(cache.len(), VERDICT_CAP - 1);
        assert!(!cache.contains_key("p0"));
        assert!(cache.contains_key(&format!("p{}", VERDICT_CAP - 1)));
        cache.insert("new".to_owned(), verdict(now));
        assert_eq!(cache.len(), VERDICT_CAP);
    }

    #[test]
    #[cfg(unix)]
    fn plain_file_verdict_is_kept_until_invalidated() {
        let root = scratch("verdict-keep");
        let file = root.join("a.jpg");
        fs::write(&file, b"x").unwrap();
        let path = file.to_str().unwrap().to_owned();
        let roots = vec![root.clone()];
        assert!(sandboxed_display_path(&path, &roots).is_some());
        // Gone from disk, still memoized (no syscalls while scrolling).
        fs::remove_file(&file).unwrap();
        assert!(sandboxed_display_path(&path, &roots).is_some());
        // The file update for that path drops the verdict.
        invalidate_display_path(&path);
        assert!(sandboxed_display_path(&path, &roots).is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    #[cfg(unix)]
    fn invalidating_a_path_drops_every_roots_variant_and_no_other_path() {
        // A parallel sweep clears the memo, which would hide what is kept.
        let _guard = lock_shared_media_cache();
        let root = scratch("verdict-variants");
        let other_root = scratch("verdict-variants-other");
        let (a, b) = (root.join("a.jpg"), root.join("b.jpg"));
        fs::write(&a, b"x").unwrap();
        fs::write(&b, b"x").unwrap();
        let (a, b) = (
            a.to_str().unwrap().to_owned(),
            b.to_str().unwrap().to_owned(),
        );
        let narrow = vec![root.clone()];
        let wide = vec![other_root.clone(), root.clone()];
        for roots in [&narrow, &wide] {
            assert!(sandboxed_display_path(&a, roots).is_some());
            assert!(sandboxed_display_path(&b, roots).is_some());
        }
        fs::remove_file(&a).unwrap();
        fs::remove_file(&b).unwrap();
        invalidate_display_path(&a);
        for roots in [&narrow, &wide] {
            assert!(sandboxed_display_path(&a, roots).is_none());
            // Still memoized: its file is gone but nothing invalidated it.
            assert!(sandboxed_display_path(&b, roots).is_some());
        }
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&other_root);
    }

    #[test]
    #[cfg(unix)]
    fn symlink_verdict_is_rechecked_quickly() {
        let root = scratch("verdict-link");
        let outside = scratch("verdict-outside");
        let target = outside.join("secret");
        fs::write(&target, b"x").unwrap();
        let link = root.join("l");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let roots = vec![root.clone()];
        let path = link.to_str().unwrap().to_owned();
        assert!(sandboxed_display_path(&path, &roots).is_none());
        // A symlink never gets the long TTL even when it points inside.
        let inside = root.join("real");
        fs::write(&inside, b"x").unwrap();
        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&inside, &link).unwrap();
        let key = roots_key(&roots);
        invalidate_display_path(&path);
        assert!(sandboxed_display_path(&path, &roots).is_some());
        let ttl = VERDICTS
            .lock_or_recover()
            .get(&path)
            .and_then(|variants| variants.iter().find(|v| v.roots == key).map(|v| v.ttl));
        assert_eq!(ttl, Some(VERDICT_TTL));
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&outside);
    }

    #[test]
    fn sweep_removes_dirs_at_once_and_tombstones_in_background() {
        let _guard = lock_shared_media_cache();
        let base = media_cache_base();
        fs::create_dir_all(base.join("x")).unwrap();
        fs::write(base.join("x").join("f"), b"1").unwrap();
        let tombstones = sweep_media_caches_now();
        assert!(!cache_temp_dir().join("quill-media-cache").exists());
        // The tombstones disappear once the sweep thread has run.
        assert!(tombstones.is_some_and(|thread| thread.join().is_ok()));
        let temp = cache_temp_dir();
        let has_tomb = fs::read_dir(&temp).is_ok_and(|rd| {
            rd.flatten().any(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                n.starts_with("quill-media-cache") && n.contains(TOMB_MARK)
            })
        });
        assert!(!has_tomb);
    }

    /// A display check that began before a sweep does not keep its verdict.
    #[test]
    fn a_check_that_began_before_a_sweep_keeps_no_verdict() {
        let _guard = lock_shared_media_cache();
        let candidate = "/quill-test/swept-away.png";
        let roots = roots_key(&[PathBuf::from("/quill-test")]);
        let began = SWEEP_GENERATION.load(Ordering::Acquire);
        let _ = sweep_account_media_cache_now(&crate::ids::AccountKey("sweep-gen".into()));
        remember_verdict(candidate, roots, began, None, VERDICT_TTL_PLAIN);
        assert!(!VERDICTS.lock_or_recover().contains_key(candidate));
        let now = SWEEP_GENERATION.load(Ordering::Acquire);
        remember_verdict(candidate, roots, now, None, VERDICT_TTL);
        assert!(VERDICTS.lock_or_recover().contains_key(candidate));
        invalidate_display_path(candidate);
    }

    fn scratch(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "quill-sandbox-{}-{}-{}",
            label,
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
    fn mode_of(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    #[cfg(unix)]
    fn secure_create_dir_is_owner_only() {
        let target = std::env::temp_dir().join(format!(
            "quill-secure-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        secure_create_dir(&target).unwrap();
        assert_eq!(mode_of(&target), 0o700, "cache dir must be 0700");
        let _ = fs::remove_dir_all(&target);
    }

    #[test]
    #[cfg(unix)]
    fn secure_create_dir_repairs_loose_permissions() {
        let target = std::env::temp_dir().join(format!(
            "quill-repair-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        // Pre-existing world-readable dir (the old 0755 layout).
        fs::create_dir_all(&target).unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&target, fs::Permissions::from_mode(0o755)).unwrap();
        secure_create_dir(&target).unwrap();
        assert_eq!(mode_of(&target), 0o700, "pre-existing dir is tightened");
        let _ = fs::remove_dir_all(&target);
    }

    #[test]
    fn secure_create_dir_replaces_symlink_without_following() {
        #[cfg(not(unix))]
        return;
        let victim = scratch("victim");
        let link = std::env::temp_dir().join(format!(
            "quill-link-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        #[cfg(unix)]
        std::os::unix::fs::symlink(&victim, &link).unwrap();
        secure_create_dir(&link).unwrap();
        assert!(
            fs::symlink_metadata(&link).unwrap().is_dir()
                && !fs::symlink_metadata(&link)
                    .unwrap()
                    .file_type()
                    .is_symlink(),
            "planted symlink is replaced by a real directory"
        );
        assert!(
            fs::read_dir(&victim).unwrap().next().is_none(),
            "symlink target is never written through"
        );
        let _ = fs::remove_dir_all(&link);
        let _ = fs::remove_dir_all(&victim);
    }

    #[test]
    fn secure_create_dir_rejects_paths_outside_temp() {
        for outside in ["/quill-secure-outside-temp-test", "/"] {
            assert!(
                secure_create_dir(Path::new(outside)).is_err(),
                "must not manage directories outside the temp dir: {outside}"
            );
        }
    }

    #[test]
    fn secure_create_dir_rejects_parent_traversal() {
        // Shares `{temp}/quill-media-cache` with the viewer-cache sweep test.
        let _guard = lock_shared_media_cache();
        // `temp/quill-media-cache/../evil` strips to an under-temp path, but
        // `..` must never reach symlink_metadata's resolution.
        let traversal = cache_temp_dir()
            .join("quill-media-cache")
            .join("..")
            .join("quill-evil-traversal");
        assert!(
            secure_create_dir(&traversal).is_err(),
            "parent traversal must fail closed"
        );
        assert!(
            !cache_temp_dir().join("quill-evil-traversal").exists(),
            "traversal must not create anything outside the cache tree"
        );
    }

    #[test]
    #[cfg(unix)]
    fn restrict_file_is_owner_only() {
        let dir = scratch("restrict");
        let file = dir.join("frame.png");
        fs::write(&file, b"png").unwrap();
        restrict_file(&file).unwrap();
        assert_eq!(mode_of(&file), 0o600, "frame file must be 0600");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn accepts_file_under_tdlib_files() {
        let root = scratch("ok");
        let tdlib_files = root.join("files");
        fs::create_dir_all(&tdlib_files).unwrap();
        let photo = tdlib_files.join("thumb.png");
        fs::write(&photo, [1, 2, 3]).unwrap();
        let got =
            sandboxed_display_path(photo.to_str().unwrap(), std::slice::from_ref(&tdlib_files));
        assert_eq!(got, Some(std::fs::canonicalize(&photo).unwrap()));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_path_outside_roots() {
        let root = scratch("out");
        let tdlib_files = root.join("files");
        fs::create_dir_all(&tdlib_files).unwrap();
        let outside = root.join("evil.png");
        fs::write(&outside, [9]).unwrap();
        assert_eq!(
            sandboxed_display_path(outside.to_str().unwrap(), &[tdlib_files]),
            None
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_empty_and_missing() {
        assert_eq!(sandboxed_display_path("", &[PathBuf::from("/tmp")]), None);
        assert_eq!(
            sandboxed_display_path("/no/such/quill-media.png", &[PathBuf::from("/tmp")]),
            None
        );
    }

    #[test]
    fn demo_allowlist_file_is_accepted() {
        let root = scratch("demo");
        let fixture = root.join("demo-thumb.png");
        fs::write(&fixture, [4, 5]).unwrap();
        let got = sandboxed_display_path(fixture.to_str().unwrap(), std::slice::from_ref(&fixture));
        assert_eq!(got, Some(std::fs::canonicalize(&fixture).unwrap()));
        let dir_root = scratch("demo-dir");
        let fixtures = dir_root.join("fixtures");
        fs::create_dir_all(&fixtures).unwrap();
        let nested = fixtures.join("demo-thumb.png");
        fs::write(&nested, [6]).unwrap();
        let got = sandboxed_display_path(nested.to_str().unwrap(), &[fixtures]);
        assert_eq!(got, Some(std::fs::canonicalize(&nested).unwrap()));
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&dir_root);
    }

    #[test]
    fn pick_send_path_requires_existing_file() {
        let root = scratch("pick");
        let file = root.join("photo.png");
        fs::write(&file, [1]).unwrap();
        let got = pick_send_path(&file).unwrap();
        assert_eq!(got, std::fs::canonicalize(&file).unwrap());
        assert!(pick_send_path(&root.join("missing.png")).is_none());
        assert!(!is_explicit_send_path(Path::new("/etc/passwd"), &file));
        assert!(is_explicit_send_path(&file, &got));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn pick_send_path_is_independent_of_display_roots() {
        // Sending uses the explicit pick, not the display allowlist.
        let root = scratch("send-any");
        let outside = root.join("picked.bin");
        fs::write(&outside, [2]).unwrap();
        let picked = pick_send_path(&outside).unwrap();
        assert!(is_explicit_send_path(&outside, &picked));
        assert_eq!(
            sandboxed_display_path(outside.to_str().unwrap(), &[root.join("files")]),
            None
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escape() {
        let root = scratch("link");
        let tdlib_files = root.join("files");
        fs::create_dir_all(&tdlib_files).unwrap();
        let outside = root.join("outside.png");
        fs::write(&outside, [7]).unwrap();
        let link = tdlib_files.join("alias.png");
        match std::os::unix::fs::symlink(&outside, &link) {
            Ok(()) => {
                assert_eq!(
                    sandboxed_display_path(link.to_str().unwrap(), &[tdlib_files]),
                    None
                );
            }
            Err(_) => {
                // Environment without symlink permission: skip the escape case.
            }
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_verdict_never_crosses_root_sets() {
        let _guard = lock_shared_media_cache();
        let inside = scratch("roots-in");
        let other = scratch("roots-other");
        let file = inside.join("a.jpg");
        fs::write(&file, b"x").unwrap();
        let path = file.to_str().unwrap().to_owned();
        let allowed = vec![inside.clone()];
        let blocked = vec![other.clone()];
        assert!(sandboxed_display_path(&path, &allowed).is_some());
        assert!(sandboxed_display_path(&path, &blocked).is_none());
        assert!(sandboxed_display_path(&path, &allowed).is_some());
        invalidate_display_path(&path);
        assert!(sandboxed_display_path(&path, &blocked).is_none());
        assert!(sandboxed_display_path(&path, &allowed).is_some());
        assert!(sandboxed_display_path(&path, &blocked).is_none());
        let _ = fs::remove_dir_all(&inside);
        let _ = fs::remove_dir_all(&other);
    }
}
