//! Event-driven watcher for a single theme file on Linux (`inotify`).
//!
//! Watches the file's parent directory (and, when the path is a symlink, the
//! target's parent directory too) for `IN_CLOSE_WRITE`, `IN_MOVED_TO` and
//! `IN_CREATE` events on the file's name. Watching the parent directory
//! survives atomic temp-file + `rename()` replacements. A watched directory
//! that is deleted or moved away (`IN_DELETE_SELF`, `IN_MOVE_SELF`,
//! `IN_IGNORED`) invalidates its watch: a lost symlink-target directory is
//! watched again where the link now points, a lost primary directory ends
//! the watch so its owner can place a new one.
#![deny(clippy::indexing_slicing)]

#[cfg(target_os = "linux")]
mod linux {
    use std::ffi::{CString, OsString};
    use std::io;
    use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    const WATCH_MASK: u32 = libc::IN_CLOSE_WRITE
        | libc::IN_MOVED_TO
        | libc::IN_CREATE
        | libc::IN_DELETE_SELF
        | libc::IN_MOVE_SELF;
    const INVALIDATED_MASK: u32 = libc::IN_IGNORED | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF;
    const HEADER_SIZE: usize = std::mem::size_of::<libc::inotify_event>();

    /// What a drain of the `inotify` queue found.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum WatchEvent {
        /// Nothing that concerns the watched file.
        Unchanged,
        /// The watched file (or the file its symlink points to) changed.
        Changed,
        /// The primary parent directory's watch is gone (deleted or moved):
        /// no further events will arrive; place a new watch.
        Invalidated,
    }

    /// What one batch of raw events says, worst first by `Ord`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Seen {
        Nothing,
        Changed,
        TargetInvalidated,
        PrimaryInvalidated,
    }

    struct Target {
        wd: libc::c_int,
        file_name: OsString,
    }

    /// Target filter paired with an `inotify` descriptor from [`FileWatcher::into_parts`].
    pub struct WatchTargets {
        /// Watch on the watched path's own parent directory.
        primary: Target,
        /// Watch on the symlink target's parent directory, while the watched
        /// path resolves somewhere else.
        symlink_target: Option<Target>,
    }

    impl WatchTargets {
        /// Watch where `path` currently resolves to, dropping the watch on
        /// where it resolved before. A broken link or a plain file clears it.
        fn refresh_symlink_target(&mut self, fd: BorrowedFd<'_>, path: &Path) {
            let next = std::fs::canonicalize(path)
                .ok()
                .filter(|canonical| canonical.as_path() != path)
                .and_then(|canonical| watch_parent(fd, &canonical).ok());
            let old = std::mem::replace(&mut self.symlink_target, next);
            if let Some(old) = old {
                let kept = self
                    .symlink_target
                    .as_ref()
                    .is_some_and(|next| next.wd == old.wd);
                if old.wd != self.primary.wd && !kept {
                    // SAFETY: `fd` is an open inotify fd. A watch the kernel
                    // already removed answers EINVAL, which is fine.
                    unsafe { libc::inotify_rm_watch(fd.as_raw_fd(), old.wd) };
                }
            }
        }

        /// Drain all pending `inotify` events from `fd` without blocking and
        /// say what they mean for the watched file. Overflowed queues count
        /// as a change. Refreshes the symlink target watch when `path` is
        /// re-linked or its target directory is replaced.
        pub fn drain(&mut self, fd: BorrowedFd<'_>, path: &Path) -> io::Result<WatchEvent> {
            let mut buf = [0u8; 4096];
            let mut seen = Seen::Nothing;
            loop {
                // SAFETY: `fd` is an open non-blocking inotify fd and `buf` is writable for `buf.len()`.
                let n = unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
                if n < 0 {
                    let err = io::Error::last_os_error();
                    match err.raw_os_error() {
                        Some(libc::EINTR) => continue,
                        Some(libc::EAGAIN) => break,
                        _ => return Err(err),
                    }
                }
                let Ok(len) = usize::try_from(n) else {
                    break;
                };
                if len == 0 {
                    break;
                }
                if let Some(chunk) = buf.get(..len) {
                    seen = seen.max(classify(chunk, &self.primary, self.symlink_target.as_ref()));
                }
            }
            Ok(match seen {
                Seen::Nothing => WatchEvent::Unchanged,
                Seen::PrimaryInvalidated => WatchEvent::Invalidated,
                Seen::Changed | Seen::TargetInvalidated => {
                    self.refresh_symlink_target(fd, path);
                    WatchEvent::Changed
                }
            })
        }
    }

    /// An open Linux `inotify` handle watching one theme file path (and its
    /// symlink target, if any). Closing happens automatically on drop.
    pub struct FileWatcher {
        fd: OwnedFd,
        targets: WatchTargets,
    }

    impl AsFd for FileWatcher {
        fn as_fd(&self) -> BorrowedFd<'_> {
            self.fd.as_fd()
        }
    }

    impl FileWatcher {
        /// Start watching `path`. Fails if `inotify` cannot be opened or no
        /// watch can be placed on `path`'s parent directory. Touches the
        /// file system: call it off the UI thread.
        pub fn new(path: &Path) -> io::Result<Self> {
            // SAFETY: `inotify_init1` only takes flag bits and returns a new fd or -1.
            let raw = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
            if raw < 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: `raw` is a fresh, owned file descriptor returned by `inotify_init1`.
            let fd = unsafe { OwnedFd::from_raw_fd(raw) };
            let mut targets = WatchTargets {
                primary: watch_parent(fd.as_fd(), path)?,
                symlink_target: None,
            };
            targets.refresh_symlink_target(fd.as_fd(), path);
            Ok(Self { fd, targets })
        }

        /// Split into the owned `inotify` descriptor (for `async_io::Async`)
        /// and its mutable target filter.
        pub fn into_parts(self) -> (OwnedFd, WatchTargets) {
            (self.fd, self.targets)
        }

        /// Drain all pending `inotify` events without blocking.
        pub fn drain(&mut self, path: &Path) -> io::Result<WatchEvent> {
            self.targets.drain(self.fd.as_fd(), path)
        }
    }

    /// Place a watch on `path`'s parent directory, filtering on its file name.
    fn watch_parent(fd: BorrowedFd<'_>, path: &Path) -> io::Result<Target> {
        let Some((parent, file_name)) = parent_and_name(path) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "theme path has no file name",
            ));
        };
        let c_dir = CString::new(parent.as_os_str().as_bytes())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "NUL in path"))?;
        // SAFETY: `fd` is an open inotify fd and `c_dir` is a valid NUL-terminated path.
        let wd = unsafe { libc::inotify_add_watch(fd.as_raw_fd(), c_dir.as_ptr(), WATCH_MASK) };
        if wd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Target { wd, file_name })
    }

    fn parent_and_name(path: &Path) -> Option<(PathBuf, OsString)> {
        let name = path.file_name()?.to_os_string();
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        Some((parent, name))
    }

    /// Classify one batch of raw `inotify_event` records against the watches.
    fn classify(bytes: &[u8], primary: &Target, symlink_target: Option<&Target>) -> Seen {
        let mut seen = Seen::Nothing;
        let mut offset: usize = 0;
        while let Some(header_end) = offset.checked_add(HEADER_SIZE)
            && let Some(header) = bytes.get(offset..header_end)
        {
            let Some(wd) = i32_at(header, 0) else {
                break;
            };
            let Some(mask) = u32_at(header, 4) else {
                break;
            };
            let Some(name_len) = u32_at(header, 12).and_then(|v| usize::try_from(v).ok()) else {
                break;
            };
            let Some(next) = header_end.checked_add(name_len) else {
                break;
            };
            let Some(raw_name) = bytes.get(header_end..next) else {
                break;
            };
            offset = next;
            if (mask & libc::IN_Q_OVERFLOW) != 0 {
                seen = seen.max(Seen::Changed);
                continue;
            }
            if (mask & INVALIDATED_MASK) != 0 {
                if wd == primary.wd {
                    return Seen::PrimaryInvalidated;
                }
                if symlink_target.is_some_and(|t| t.wd == wd) {
                    seen = seen.max(Seen::TargetInvalidated);
                }
                continue;
            }
            let end = raw_name
                .iter()
                .position(|&b| b == 0)
                .unwrap_or(raw_name.len());
            let name = raw_name.get(..end).unwrap_or_default();
            let matches = |t: &Target| t.wd == wd && t.file_name.as_bytes() == name;
            if matches(primary) || symlink_target.is_some_and(matches) {
                seen = seen.max(Seen::Changed);
            }
        }
        seen
    }

    fn i32_at(bytes: &[u8], at: usize) -> Option<i32> {
        let end = at.checked_add(4)?;
        let slice: [u8; 4] = bytes.get(at..end)?.try_into().ok()?;
        Some(i32::from_ne_bytes(slice))
    }

    fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
        let end = at.checked_add(4)?;
        let slice: [u8; 4] = bytes.get(at..end)?.try_into().ok()?;
        Some(u32::from_ne_bytes(slice))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::os::unix::fs::symlink;

        fn fresh_root(name: &str) -> PathBuf {
            let root = crate::scratch::process_dir(name);
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).expect("dir");
            // Resolved, so only the links a test makes differ from their target.
            std::fs::canonicalize(&root).expect("canonical root")
        }

        /// One raw `inotify_event` record with a NUL-padded name.
        fn event(wd: i32, mask: u32, name: &[u8]) -> Vec<u8> {
            let padded = if name.is_empty() { 0 } else { name.len() + 1 };
            let mut out = Vec::with_capacity(HEADER_SIZE + padded);
            out.extend_from_slice(&wd.to_ne_bytes());
            out.extend_from_slice(&mask.to_ne_bytes());
            out.extend_from_slice(&0u32.to_ne_bytes());
            out.extend_from_slice(&u32::try_from(padded).expect("len").to_ne_bytes());
            out.extend_from_slice(name);
            out.resize(HEADER_SIZE + padded, 0);
            out
        }

        fn target(wd: i32, name: &str) -> Target {
            Target {
                wd,
                file_name: name.into(),
            }
        }

        fn atomic_link(link: &Path, to: &Path) {
            let staged = link.with_extension("link-new");
            symlink(to, &staged).expect("stage link");
            std::fs::rename(&staged, link).expect("swap link");
        }

        #[test]
        fn detects_overwrite_atomic_rename_and_ignores_siblings() {
            let root = fresh_root("theme-watch-basic");
            let target = root.join("wal.tdesktop-theme");
            std::fs::write(&target, b"windowBg: #000000;").expect("seed");

            let mut watcher = FileWatcher::new(&target).expect("watcher");
            assert_eq!(watcher.drain(&target).expect("idle"), WatchEvent::Unchanged);

            // Unrelated sibling file does not trigger.
            std::fs::write(root.join("other.txt"), b"hi").expect("sibling");
            assert_eq!(
                watcher.drain(&target).expect("sibling"),
                WatchEvent::Unchanged
            );

            // In-place overwrite triggers.
            std::fs::write(&target, b"windowBg: #111111;").expect("overwrite");
            assert_eq!(
                watcher.drain(&target).expect("overwrite"),
                WatchEvent::Changed
            );
            assert_eq!(
                watcher.drain(&target).expect("drained"),
                WatchEvent::Unchanged
            );

            // Atomic temp + rename (walogram / zip -FS / mv -f) triggers.
            let staged = root.join("wal.tdesktop-theme.new");
            std::fs::write(&staged, b"windowBg: #222222;").expect("stage");
            std::fs::rename(&staged, &target).expect("rename");
            assert_eq!(watcher.drain(&target).expect("rename"), WatchEvent::Changed);

            let _ = std::fs::remove_dir_all(&root);
        }

        #[test]
        fn detects_atomic_replace_of_symlink_target() {
            let root = fresh_root("theme-watch-symlink");
            let cache = root.join("cache");
            let themes = root.join("themes");
            std::fs::create_dir_all(&cache).expect("cache");
            std::fs::create_dir_all(&themes).expect("themes");

            let real_file = cache.join("wal.tdesktop-theme");
            let link_file = themes.join("wal.tdesktop-theme");
            std::fs::write(&real_file, b"windowBg: #101010;").expect("real");
            symlink(&real_file, &link_file).expect("symlink");

            let mut watcher = FileWatcher::new(&link_file).expect("watcher");
            assert_eq!(
                watcher.drain(&link_file).expect("idle"),
                WatchEvent::Unchanged
            );

            let staged = cache.join("wal.tdesktop-theme.new");
            std::fs::write(&staged, b"windowBg: #202020;").expect("stage");
            std::fs::rename(&staged, &real_file).expect("rename");
            assert_eq!(
                watcher.drain(&link_file).expect("target"),
                WatchEvent::Changed
            );

            let _ = std::fs::remove_dir_all(&root);
        }

        #[test]
        fn relinking_moves_the_target_watch_and_removes_the_old_one() {
            let root = fresh_root("theme-watch-relink");
            let dir1 = root.join("dir1");
            let dir2 = root.join("dir2");
            let themes = root.join("themes");
            for dir in [&dir1, &dir2, &themes] {
                std::fs::create_dir_all(dir).expect("dir");
            }
            let a = dir1.join("a.tdesktop-theme");
            let b = dir2.join("b.tdesktop-theme");
            std::fs::write(&a, b"windowBg: #101010;").expect("a");
            std::fs::write(&b, b"windowBg: #202020;").expect("b");
            let link = themes.join("wal.tdesktop-theme");
            symlink(&a, &link).expect("link");

            let mut watcher = FileWatcher::new(&link).expect("watcher");
            let old_wd = watcher
                .targets
                .symlink_target
                .as_ref()
                .map(|t| t.wd)
                .expect("target watched");

            atomic_link(&link, &b);
            assert_eq!(watcher.drain(&link).expect("relink"), WatchEvent::Changed);
            let new = watcher.targets.symlink_target.as_ref().expect("new target");
            assert_ne!(new.wd, old_wd);
            assert_eq!(new.file_name, OsString::from("b.tdesktop-theme"));
            // The old watch is gone: removing it again fails.
            // SAFETY: the fd is open; `inotify_rm_watch` only reads its arguments.
            let again = unsafe { libc::inotify_rm_watch(watcher.fd.as_raw_fd(), old_wd) };
            assert_eq!(again, -1);

            std::fs::write(&a, b"windowBg: #111111;").expect("write a");
            assert_eq!(
                watcher.drain(&link).expect("old target"),
                WatchEvent::Unchanged
            );
            std::fs::write(&b, b"windowBg: #222222;").expect("write b");
            assert_eq!(
                watcher.drain(&link).expect("new target"),
                WatchEvent::Changed
            );

            // A regular file in place of the link drops the target watch.
            let staged = themes.join("wal.tdesktop-theme.new");
            std::fs::write(&staged, b"windowBg: #333333;").expect("stage");
            std::fs::rename(&staged, &link).expect("replace link");
            assert_eq!(
                watcher.drain(&link).expect("plain file"),
                WatchEvent::Changed
            );
            assert!(watcher.targets.symlink_target.is_none());
            std::fs::write(&b, b"windowBg: #444444;").expect("write b again");
            assert_eq!(
                watcher.drain(&link).expect("unlinked"),
                WatchEvent::Unchanged
            );

            let _ = std::fs::remove_dir_all(&root);
        }

        #[test]
        fn deleting_or_moving_the_parent_invalidates_the_watch() {
            let root = fresh_root("theme-watch-parent-gone");
            let cache = root.join("cache");
            std::fs::create_dir_all(&cache).expect("cache");
            let file = cache.join("wal.tdesktop-theme");
            std::fs::write(&file, b"windowBg: #101010;").expect("seed");

            let mut watcher = FileWatcher::new(&file).expect("watcher");
            std::fs::rename(&cache, root.join("cache.old")).expect("move");
            assert_eq!(
                watcher.drain(&file).expect("moved"),
                WatchEvent::Invalidated
            );

            std::fs::create_dir_all(&cache).expect("recreate");
            std::fs::write(&file, b"windowBg: #202020;").expect("rewrite");
            let mut watcher = FileWatcher::new(&file).expect("re-armed");
            std::fs::remove_dir_all(&cache).expect("delete");
            assert_eq!(
                watcher.drain(&file).expect("deleted"),
                WatchEvent::Invalidated
            );

            let _ = std::fs::remove_dir_all(&root);
        }

        #[test]
        fn self_events_invalidate_only_the_watch_they_name() {
            let primary = target(1, "wal.tdesktop-theme");
            let linked = target(2, "wal.tdesktop-theme");
            for mask in [libc::IN_IGNORED, libc::IN_DELETE_SELF, libc::IN_MOVE_SELF] {
                assert_eq!(
                    classify(&event(1, mask, b""), &primary, Some(&linked)),
                    Seen::PrimaryInvalidated
                );
                assert_eq!(
                    classify(&event(2, mask, b""), &primary, Some(&linked)),
                    Seen::TargetInvalidated
                );
                // A watch already dropped (an old symlink target) is ignored.
                assert_eq!(
                    classify(&event(3, mask, b""), &primary, Some(&linked)),
                    Seen::Nothing
                );
            }
            let mut batch = event(2, libc::IN_DELETE_SELF, b"");
            batch.extend(event(1, libc::IN_CLOSE_WRITE, b"wal.tdesktop-theme"));
            batch.extend(event(1, libc::IN_IGNORED, b""));
            assert_eq!(
                classify(&batch, &primary, Some(&linked)),
                Seen::PrimaryInvalidated
            );
            assert_eq!(
                classify(
                    &event(1, libc::IN_CLOSE_WRITE, b"other"),
                    &primary,
                    Some(&linked)
                ),
                Seen::Nothing
            );
        }

        #[test]
        fn queue_overflow_always_triggers_reload() {
            let primary = target(1, "wal.tdesktop-theme");
            assert_eq!(
                classify(&event(-1, libc::IN_Q_OVERFLOW, b""), &primary, None),
                Seen::Changed
            );
        }
    }
}

#[cfg(target_os = "linux")]
pub use linux::{FileWatcher, WatchEvent, WatchTargets};
