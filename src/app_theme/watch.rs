//! Event-driven watcher for a single theme file on Linux (`inotify`).
//!
//! Watches the file's parent directory (and, when the path is a symlink, the
//! target's parent directory too) for `IN_CLOSE_WRITE`, `IN_MOVED_TO` and
//! `IN_CREATE` events on the file's name. Watching the parent directory
//! survives atomic temp-file + `rename()` replacements.

#[cfg(target_os = "linux")]
mod linux {
    use std::ffi::{CString, OsString};
    use std::io;
    use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    const WATCH_MASK: u32 = libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_CREATE;
    const HEADER_SIZE: usize = std::mem::size_of::<libc::inotify_event>();

    struct Target {
        wd: libc::c_int,
        file_name: OsString,
    }

    /// Target filter paired with an `inotify` descriptor from [`FileWatcher::into_parts`].
    pub struct WatchTargets {
        targets: Vec<Target>,
    }

    impl WatchTargets {
        fn add_path(&mut self, fd: BorrowedFd<'_>, path: &Path) -> io::Result<()> {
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
            if !self
                .targets
                .iter()
                .any(|t| t.wd == wd && t.file_name == file_name)
            {
                self.targets.push(Target { wd, file_name });
            }
            Ok(())
        }

        /// Drain all pending `inotify` events from `fd` without blocking.
        /// Returns `true` if any event matched the watched file (or the queue
        /// overflowed). Refreshes the symlink target watch when `path` is re-linked.
        pub fn drain_matching(&mut self, fd: BorrowedFd<'_>, path: &Path) -> io::Result<bool> {
            let mut buf = [0u8; 4096];
            let mut matched = false;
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
                if n == 0 {
                    break;
                }
                let Ok(len) = usize::try_from(n) else {
                    break;
                };
                if let Some(chunk) = buf.get(..len)
                    && batch_matches(chunk, &self.targets)
                {
                    matched = true;
                }
            }
            if matched
                && let Ok(canonical) = std::fs::canonicalize(path)
                && canonical != path
            {
                let _ = self.add_path(fd, &canonical);
            }
            Ok(matched)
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
        /// watch can be placed on `path`'s parent directory.
        pub fn new(path: &Path) -> io::Result<Self> {
            // SAFETY: `inotify_init1` only takes flag bits and returns a new fd or -1.
            let raw = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
            if raw < 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: `raw` is a fresh, owned file descriptor returned by `inotify_init1`.
            let fd = unsafe { OwnedFd::from_raw_fd(raw) };
            let mut targets = WatchTargets {
                targets: Vec::new(),
            };
            targets.add_path(fd.as_fd(), path)?;
            if let Ok(canonical) = std::fs::canonicalize(path)
                && canonical != path
            {
                let _ = targets.add_path(fd.as_fd(), &canonical);
            }
            Ok(Self { fd, targets })
        }

        /// Split into the owned `inotify` descriptor (for `async_io::Async`)
        /// and its mutable target filter.
        pub fn into_parts(self) -> (OwnedFd, WatchTargets) {
            (self.fd, self.targets)
        }

        /// Drain all pending `inotify` events without blocking.
        pub fn drain_matching(&mut self, path: &Path) -> io::Result<bool> {
            self.targets.drain_matching(self.fd.as_fd(), path)
        }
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

    fn batch_matches(bytes: &[u8], targets: &[Target]) -> bool {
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
            if (mask & libc::IN_Q_OVERFLOW) != 0 {
                return true;
            }
            let Some(raw_name) = bytes.get(header_end..next) else {
                break;
            };
            let end = raw_name
                .iter()
                .position(|&b| b == 0)
                .unwrap_or(raw_name.len());
            let name = raw_name.get(..end).unwrap_or_default();
            if targets
                .iter()
                .any(|t| t.wd == wd && t.file_name.as_bytes() == name)
            {
                return true;
            }
            offset = next;
        }
        false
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

        #[test]
        fn detects_overwrite_atomic_rename_and_ignores_siblings() {
            let root = crate::scratch::process_dir("theme-watch-basic");
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).expect("dir");
            let target = root.join("wal.tdesktop-theme");
            std::fs::write(&target, b"windowBg: #000000;").expect("seed");

            let mut watcher = FileWatcher::new(&target).expect("watcher");
            assert!(!watcher.drain_matching(&target).expect("idle"));

            // Unrelated sibling file does not trigger.
            std::fs::write(root.join("other.txt"), b"hi").expect("sibling");
            assert!(!watcher.drain_matching(&target).expect("sibling ignored"));

            // In-place overwrite triggers.
            std::fs::write(&target, b"windowBg: #111111;").expect("overwrite");
            assert!(watcher.drain_matching(&target).expect("overwrite matched"));
            assert!(!watcher.drain_matching(&target).expect("drained"));

            // Atomic temp + rename (walogram / zip -FS / mv -f) triggers.
            let staged = root.join("wal.tdesktop-theme.new");
            std::fs::write(&staged, b"windowBg: #222222;").expect("stage");
            std::fs::rename(&staged, &target).expect("rename");
            assert!(watcher.drain_matching(&target).expect("rename matched"));

            let _ = std::fs::remove_dir_all(&root);
        }

        #[test]
        fn detects_atomic_replace_of_symlink_target() {
            let root = crate::scratch::process_dir("theme-watch-symlink");
            let _ = std::fs::remove_dir_all(&root);
            let cache = root.join("cache");
            let themes = root.join("themes");
            std::fs::create_dir_all(&cache).expect("cache");
            std::fs::create_dir_all(&themes).expect("themes");

            let real_file = cache.join("wal.tdesktop-theme");
            let link_file = themes.join("wal.tdesktop-theme");
            std::fs::write(&real_file, b"windowBg: #101010;").expect("real");
            symlink(&real_file, &link_file).expect("symlink");

            let mut watcher = FileWatcher::new(&link_file).expect("watcher");
            assert!(!watcher.drain_matching(&link_file).expect("idle"));

            let staged = cache.join("wal.tdesktop-theme.new");
            std::fs::write(&staged, b"windowBg: #202020;").expect("stage");
            std::fs::rename(&staged, &real_file).expect("rename");
            assert!(
                watcher
                    .drain_matching(&link_file)
                    .expect("symlink target matched")
            );

            let _ = std::fs::remove_dir_all(&root);
        }

        #[test]
        fn queue_overflow_always_triggers_reload() {
            let mut buf = vec![0u8; HEADER_SIZE];
            buf[4..8].copy_from_slice(&libc::IN_Q_OVERFLOW.to_ne_bytes());
            assert!(batch_matches(&buf, &[]));
        }
    }
}

#[cfg(target_os = "linux")]
pub use linux::{FileWatcher, WatchTargets};
