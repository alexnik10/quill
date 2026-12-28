//! Files handed to Quill from outside the window, to be sent to a chat of
//! the user's choosing: the Windows "Send to" menu entry, a file dropped on
//! the executable or the Dock icon, `quill <file>` on any platform.
//!
//! tdesktop's `Core::Launcher` treats every argument that is not a known
//! flag (and everything after `--`) as a "start URL"; `Application::
//! checkStartUrls` opens `tg:` links and collects the local files, and
//! `MainWidget::handleStartFiles` shows the "Forward to…" recipient box
//! (`ShowChooseRecipientBox`) before the files reach the send-files dialog.
//! This module is the argument half: it splits argv into links and files,
//! carries files over the single-instance socket, and queues them for the UI
//! poll loop, the way `deep_link_inbox` does for links.
//!
//! Files are untrusted input (any local process can launch Quill with any
//! path), so nothing is sent from here: the user still picks the chat and
//! confirms in the composer.
#![deny(clippy::indexing_slicing)]

use crate::locks::LockExt;
use crate::style::start::CLASSIC_OPTION;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Longest argument honored (tdesktop cuts each argument at 8192).
const MAX_ARG_BYTES: usize = 8192;
/// Files kept waiting for the UI.
const MAX_QUEUED: usize = 256;
/// Prefix of a file path forwarded to the running instance, so the owner
/// can tell it from a link or a flag.
const FORWARD_PREFIX: &str = "--send-file=";
/// Prefix of a Wayland activation token (`XDG_ACTIVATION_TOKEN` /
/// `DESKTOP_STARTUP_ID`) forwarded from a second launch so the running
/// instance can raise its window on compositors that require a launcher token.
const ACTIVATION_TOKEN_PREFIX: &str = "--activation-token=";
/// Asks a running Quill to quit (tdesktop `-quit`, which its Windows jump
/// list and Linux desktop action pass). `-quit` is accepted too.
pub const QUIT_FLAG: &str = "--quit";
/// GPUI's Windows jump list launches `quill --dock-action <index>`; Quill's
/// only task there, "Quit Quill", is index 0.
const DOCK_ACTION_FLAG: &str = "--dock-action";
const DOCK_ACTION_QUIT: &str = "0";

/// Whether the launch arguments ask the running Quill to quit: `--quit`,
/// tdesktop's `-quit`, or the jump list's "Quit Quill" task.
pub fn quit_requested(args: &[String]) -> bool {
    let mut flags = args.iter().take_while(|arg| arg.as_str() != "--");
    let mut wanted = false;
    while let Some(arg) = flags.next() {
        match arg.as_str() {
            QUIT_FLAG | "-quit" => wanted = true,
            DOCK_ACTION_FLAG => {
                wanted |= flags.next().map(String::as_str) == Some(DOCK_ACTION_QUIT)
            }
            _ => {}
        }
    }
    wanted
}

/// What the launch arguments ask for.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct StartArgs {
    /// `tg:` / `t.me` links, sanitized, in order.
    pub links: Vec<String>,
    /// Existing local files and folders, absolute, in order.
    pub files: Vec<PathBuf>,
}

/// Splits launch arguments (without the program name) into links and files.
///
/// Flags (`--start-minimized`, `--connect-smoke`, ...) are skipped until a
/// bare `--`; after it everything is positional, which is how the Windows
/// "Send to" shortcut passes file names that may start with a dash.
/// Relative paths resolve against `cwd`. Names that do not exist are dropped.
pub fn parse_start_args(args: &[String], cwd: &Path) -> StartArgs {
    let mut parsed = StartArgs::default();
    let mut positional = false;
    let mut skip_value = false;
    for arg in args {
        if std::mem::take(&mut skip_value) {
            continue;
        }
        if !positional && arg == "--" {
            positional = true;
            continue;
        }
        if !positional && arg.starts_with('-') {
            // The jump list's index is the flag's value, not a file name.
            skip_value = arg == DOCK_ACTION_FLAG;
            continue;
        }
        if arg.len() > MAX_ARG_BYTES {
            continue;
        }
        if let Some(link) = crate::deep_link_inbox::sanitize_link(arg) {
            parsed.links.push(link);
        } else if let Some(file) = resolve_file(arg, cwd)
            && !parsed.files.contains(&file)
        {
            parsed.files.push(file);
        }
    }
    parsed
}

/// A launch argument as an existing absolute path: a plain path (relative
/// to `cwd`) or a `file://` URL (what macOS and file managers hand over).
fn resolve_file(arg: &str, cwd: &Path) -> Option<PathBuf> {
    let arg = arg.trim();
    if arg.is_empty() || arg.chars().any(char::is_control) {
        return None;
    }
    let path = match arg.get(..7).filter(|p| p.eq_ignore_ascii_case("file://")) {
        Some(_) => file_url_path(arg.get(7..).unwrap_or_default())?,
        None => PathBuf::from(arg),
    };
    let path = if path.is_absolute() {
        path
    } else {
        cwd.join(path)
    };
    path.exists().then_some(path)
}

/// The path of a `file://` URL body (`/home/a%20b`, `localhost/C:/x`).
fn file_url_path(rest: &str) -> Option<PathBuf> {
    let rest = rest.trim_prefix("localhost");
    let decoded = percent_decode(rest)?;
    // `/C:/Users/a` names `C:\Users\a` on Windows.
    let bytes = decoded.as_bytes();
    let decoded = if cfg!(windows) && matches!(bytes, [b'/', _, b':', ..]) {
        decoded.get(1..).unwrap_or_default().to_string()
    } else {
        decoded
    };
    if !cfg!(windows) && !decoded.starts_with('/') {
        return None;
    }
    Some(PathBuf::from(decoded))
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&byte) = bytes.get(i) {
        if byte == b'%' {
            out.push(u8::from_str_radix(input.get(i + 1..i + 3)?, 16).ok()?);
            i += 3;
        } else {
            out.push(byte);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// What a second launch sends the running instance: its links and flags
/// (`--start-minimized`, `--start-classic`, `--quit`) as the instance already understands them,
/// plus one `--send-file=<absolute path>` per file and any Wayland activation
/// token from the launcher's environment.
pub fn forwarded_args(args: &[String], cwd: &Path) -> Vec<String> {
    let token = launch_activation_token();
    forwarded_args_with_activation(args, cwd, token.as_deref())
}

/// Pure half of [`forwarded_args`], taking the launcher's Wayland activation
/// token explicitly.
pub fn forwarded_args_with_activation(
    args: &[String],
    cwd: &Path,
    activation_token: Option<&str>,
) -> Vec<String> {
    if quit_requested(args) {
        return vec![QUIT_FLAG.to_string()];
    }
    let parsed = parse_start_args(args, cwd);
    let start_minimized = args.iter().any(|arg| arg == "--start-minimized");
    let token = (!start_minimized)
        .then_some(activation_token)
        .flatten()
        .and_then(crate::deep_link_inbox::sanitize_activation_token);
    parsed
        .links
        .into_iter()
        .chain(
            parsed
                .files
                .iter()
                .map(|file| format!("{FORWARD_PREFIX}{}", file.display())),
        )
        .chain(token.map(|token| format!("{ACTIVATION_TOKEN_PREFIX}{token}")))
        .chain(start_minimized.then(|| "--start-minimized".to_string()))
        .chain(crate::style::start::option_given(args).then(|| CLASSIC_OPTION.to_string()))
        .collect()
}

/// The Wayland activation token the desktop launcher placed in this process's
/// environment (`XDG_ACTIVATION_TOKEN`, falling back to `DESKTOP_STARTUP_ID`).
fn launch_activation_token() -> Option<String> {
    #[cfg(unix)]
    {
        for key in ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"] {
            if let Ok(value) = std::env::var(key)
                && let Some(token) = crate::deep_link_inbox::sanitize_activation_token(&value)
            {
                return Some(token);
            }
        }
    }
    None
}

/// What a launch that installs a staged update passes on to the new version
/// (tdesktop's updater relaunches with `-autostart` and `-startintray`):
/// `--start-minimized` and `--start-classic`, then after `--` the links and the files, absolute, so
/// [`parse_start_args`] and the deep-link check read them as this launch
/// would have. Files whose path is not valid UTF-8 are dropped.
pub fn relaunch_args(args: &[String], cwd: &Path) -> Vec<String> {
    let parsed = parse_start_args(args, cwd);
    let start_minimized = args.iter().any(|arg| arg == "--start-minimized");
    let positional: Vec<String> = parsed
        .links
        .into_iter()
        .chain(
            parsed
                .files
                .iter()
                .filter_map(|file| file.to_str().map(str::to_string)),
        )
        .collect();
    start_minimized
        .then(|| "--start-minimized".to_string())
        .into_iter()
        .chain(crate::style::start::option_given(args).then(|| CLASSIC_OPTION.to_string()))
        .chain((!positional.is_empty()).then(|| "--".to_string()))
        .chain(positional)
        .collect()
}

/// The files, activation token and remaining arguments in a forwarded
/// argument list. Each file is checked again: the sender is another process,
/// and the path must still be there.
fn split_forwarded(args: &[String]) -> (Vec<PathBuf>, Option<String>, Vec<String>) {
    let mut files = Vec::new();
    let mut activation_token = None;
    let mut rest = Vec::new();
    for arg in args {
        if let Some(path) = arg.strip_prefix(FORWARD_PREFIX) {
            let path = PathBuf::from(path);
            if path.is_absolute() && path.exists() && !files.contains(&path) {
                files.push(path);
            }
        } else if let Some(raw_token) = arg.strip_prefix(ACTIVATION_TOKEN_PREFIX) {
            if let Some(token) = crate::deep_link_inbox::sanitize_activation_token(raw_token) {
                activation_token = Some(token);
            }
        } else {
            rest.push(arg.clone());
        }
    }
    (files, activation_token, rest)
}

static INBOX: Mutex<VecDeque<PathBuf>> = Mutex::new(VecDeque::new());
/// Files the full inbox turned away, until the UI tells the user.
static DROPPED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn inbox() -> std::sync::MutexGuard<'static, VecDeque<PathBuf>> {
    INBOX.lock_or_recover()
}

/// Adds `files` that are not queued yet, up to `MAX_QUEUED`; returns how
/// many new ones did not fit (a repeated path is the same file, not a loss).
fn queue_files(queue: &mut VecDeque<PathBuf>, files: Vec<PathBuf>) -> usize {
    let mut dropped = 0;
    for file in files {
        if queue.contains(&file) {
            continue;
        }
        if queue.len() < MAX_QUEUED {
            queue.push_back(file);
        } else {
            dropped += 1;
        }
    }
    dropped
}

/// Queues files for the UI and asks for the window to be raised.
pub fn push_files(files: Vec<PathBuf>) {
    push_files_with_activation(files, None);
}

fn push_files_with_activation(files: Vec<PathBuf>, activation_token: Option<String>) {
    if files.is_empty() {
        return;
    }
    let mut queue = inbox();
    let dropped = queue_files(&mut queue, files);
    drop(queue);
    if dropped > 0 {
        DROPPED.fetch_add(dropped, std::sync::atomic::Ordering::Relaxed);
    }
    crate::deep_link_inbox::request_activation_with_token(activation_token);
}

/// Queues the files named by this process's own launch arguments.
pub fn push_launch_files(args: &[String]) {
    if let Ok(cwd) = std::env::current_dir() {
        push_files(parse_start_args(args.get(1..).unwrap_or_default(), &cwd).files);
    }
}

/// Queues the local file a `file://` URL names (what the OS URL-open
/// callback delivers for a file opened with Quill). Returns whether it did.
pub fn push_file_url(url: &str) -> bool {
    let Ok(cwd) = std::env::current_dir() else {
        return false;
    };
    let is_file_url = url
        .get(..7)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("file://"));
    match resolve_file(url, &cwd).filter(|_| is_file_url) {
        Some(file) => {
            push_files(vec![file]);
            true
        }
        None => false,
    }
}

/// Handles the arguments of a later launch (on the single-instance listener
/// thread): queue its files, then let the link handler have the rest.
pub fn handle_forwarded_launch(args: &[String]) {
    let (files, activation_token, rest) = split_forwarded(args);
    let has_files = !files.is_empty();
    if has_files {
        push_files_with_activation(files, activation_token.clone());
    }
    // Files already raise the window; a bare relaunch still must.
    if !has_files || !rest.is_empty() {
        crate::deep_link_inbox::handle_forwarded_launch_with_token(&rest, activation_token);
    }
}

/// How many files were turned away since the last call, for the toast.
pub fn take_dropped() -> usize {
    DROPPED.swap(0, std::sync::atomic::Ordering::Relaxed)
}

/// Everything queued so far, oldest first.
pub fn take_files() -> Vec<PathBuf> {
    inbox().drain(..).collect()
}

#[cfg(test)]
mod tests {
    use super::{
        ACTIVATION_TOKEN_PREFIX, FORWARD_PREFIX, MAX_ARG_BYTES, MAX_QUEUED, QUIT_FLAG, StartArgs,
        forwarded_args, forwarded_args_with_activation, parse_start_args, queue_files,
        quit_requested, relaunch_args, split_forwarded,
    };
    use std::path::PathBuf;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| arg.to_string()).collect()
    }

    fn scratch(tag: &str) -> PathBuf {
        crate::scratch::process_dir(&format!("quill-start-{tag}"))
    }

    #[test]
    fn splits_links_files_and_flags() {
        let dir = scratch("split");
        let file = dir.join("a b.txt");
        std::fs::write(&file, b"x").unwrap();
        let parsed = parse_start_args(
            &args(&[
                "--start-minimized",
                "tg://resolve?domain=durov",
                file.to_str().unwrap(),
                "https://example.com/not-ours",
                "/definitely/not/here",
            ]),
            &dir,
        );
        assert_eq!(parsed.links, vec!["tg://resolve?domain=durov"]);
        assert_eq!(parsed.files, vec![file]);
    }

    #[test]
    fn everything_after_a_double_dash_is_positional() {
        let dir = scratch("dashes");
        let odd = dir.join("-weird.txt");
        std::fs::write(&odd, b"x").unwrap();
        let before = parse_start_args(&args(&["-weird.txt"]), &dir);
        assert!(before.files.is_empty());
        let after = parse_start_args(&args(&["--", "-weird.txt", "--"]), &dir);
        assert_eq!(after.files, vec![odd]);
    }

    #[test]
    fn relative_paths_resolve_against_the_working_directory() {
        let dir = scratch("relative");
        std::fs::write(dir.join("r.png"), b"x").unwrap();
        let parsed = parse_start_args(&args(&["r.png", "missing.png"]), &dir);
        assert_eq!(parsed.files, vec![dir.join("r.png")]);
    }

    #[cfg(not(windows))]
    #[test]
    fn file_urls_are_decoded() {
        let dir = scratch("url");
        let file = dir.join("\u{e9} x.txt");
        std::fs::write(&file, b"x").unwrap();
        let url = format!("file://{}", file.to_str().unwrap().replace(' ', "%20"));
        let parsed = parse_start_args(&args(&[&url, "file://relative/x", "file:///%zz"]), &dir);
        assert_eq!(parsed.files, vec![file]);
    }

    #[test]
    fn long_and_control_arguments_are_refused() {
        let dir = scratch("refuse");
        let long = "a".repeat(MAX_ARG_BYTES + 1);
        let parsed = parse_start_args(&args(&[&long, "a\nb", " "]), &dir);
        assert_eq!(parsed, StartArgs::default());
    }

    #[test]
    fn forwarded_files_survive_the_round_trip_and_links_stay_links() {
        let dir = scratch("forward");
        let file = dir.join("f.txt");
        std::fs::write(&file, b"x").unwrap();
        let sent = forwarded_args(
            &args(&["--start-minimized", "tg:resolve?domain=a", "f.txt"]),
            &dir,
        );
        assert_eq!(
            sent,
            vec![
                "tg://resolve?domain=a".to_string(),
                format!("{FORWARD_PREFIX}{}", file.display()),
                "--start-minimized".to_string(),
            ]
        );
        let (files, token, rest) = split_forwarded(&sent);
        assert_eq!(files, vec![file]);
        assert_eq!(token, None);
        assert_eq!(rest, vec!["tg://resolve?domain=a", "--start-minimized"]);
    }

    #[test]
    fn forwarded_launch_carries_wayland_activation_token_unless_silent_or_quit() {
        let dir = scratch("activation-token");
        let bare = forwarded_args_with_activation(&[], &dir, Some("xdg-tok-123"));
        assert_eq!(bare, vec![format!("{ACTIVATION_TOKEN_PREFIX}xdg-tok-123")]);
        let (files, token, rest) = split_forwarded(&bare);
        assert!(files.is_empty());
        assert_eq!(token.as_deref(), Some("xdg-tok-123"));
        assert!(rest.is_empty());

        let with_link = forwarded_args_with_activation(
            &args(&["tg://resolve?domain=durov"]),
            &dir,
            Some("xdg-tok-456"),
        );
        let (_, token, rest) = split_forwarded(&with_link);
        assert_eq!(token.as_deref(), Some("xdg-tok-456"));
        assert_eq!(rest, vec!["tg://resolve?domain=durov"]);

        // `--start-minimized` and `--quit` must never forward a focus token.
        let silent =
            forwarded_args_with_activation(&args(&["--start-minimized"]), &dir, Some("xdg-tok"));
        assert_eq!(silent, vec!["--start-minimized"]);
        let quit = forwarded_args_with_activation(&args(&["--quit"]), &dir, Some("xdg-tok"));
        assert_eq!(quit, vec![QUIT_FLAG]);

        // Malformed tokens are ignored on both sides.
        assert!(forwarded_args_with_activation(&[], &dir, Some("bad\ntok")).is_empty());
        let (_, token, rest) = split_forwarded(&args(&[
            "--activation-token=bad tok",
            "--activation-token=   ",
        ]));
        assert_eq!(token, None);
        assert!(rest.is_empty());
    }

    #[test]
    fn an_update_relaunch_keeps_the_flags_links_and_files_of_the_launch() {
        let dir = scratch("relaunch");
        let file = dir.join("-dash.txt");
        std::fs::write(&file, b"x").unwrap();
        let launch = args(&[
            "--start-minimized",
            "tg:resolve?domain=a",
            "--",
            "-dash.txt",
        ]);
        let relaunch = relaunch_args(&launch, &dir);
        assert_eq!(
            relaunch,
            vec![
                "--start-minimized".to_string(),
                "--".to_string(),
                "tg://resolve?domain=a".to_string(),
                file.to_str().unwrap().to_string(),
            ]
        );
        // The new version reads them as this launch did, from any directory.
        let elsewhere = scratch("relaunch-cwd");
        assert_eq!(
            parse_start_args(&relaunch, &elsewhere),
            parse_start_args(&launch, &dir)
        );
        let with_program: Vec<String> = std::iter::once("quill".to_string())
            .chain(relaunch.iter().cloned())
            .collect();
        assert_eq!(
            crate::connect::detect_deep_link_arg(&with_program).as_deref(),
            Some("tg://resolve?domain=a")
        );
        assert!(relaunch_args(&args(&["--connect-smoke"]), &dir).is_empty());
    }

    #[test]
    fn a_forwarded_file_that_vanished_or_is_relative_is_dropped() {
        let (files, token, rest) = split_forwarded(&args(&[
            "--send-file=relative.txt",
            "--send-file=/no/such/file",
            "--other",
        ]));
        assert!(files.is_empty());
        assert_eq!(token, None);
        assert_eq!(rest, vec!["--other"]);
    }

    #[test]
    fn quit_flags_and_the_jump_list_task_ask_the_running_quill_to_quit() {
        assert!(quit_requested(&args(&["--quit"])));
        assert!(quit_requested(&args(&["-quit"])));
        assert!(quit_requested(&args(&["--dock-action", "0"])));
        assert!(!quit_requested(&args(&["--dock-action", "1"])));
        assert!(!quit_requested(&args(&["--dock-action"])));
        assert!(!quit_requested(&args(&["--", "--quit"])));
        assert!(!quit_requested(&args(&["tg://resolve?domain=a"])));
        let dir = scratch("quit");
        assert_eq!(
            forwarded_args(&args(&["--dock-action", "0"]), &dir),
            vec![QUIT_FLAG.to_string()]
        );
    }

    #[test]
    fn the_jump_list_index_is_never_read_as_a_file() {
        let dir = scratch("dock-index");
        std::fs::write(dir.join("0"), b"x").unwrap();
        let parsed = parse_start_args(&args(&["--dock-action", "0"]), &dir);
        assert!(parsed.files.is_empty());
    }

    /// 05-033: files past the queue's size are counted, not lost silently;
    /// a path queued twice is not counted.
    #[test]
    fn files_that_do_not_fit_are_counted() {
        let mut queue = std::collections::VecDeque::new();
        let files: Vec<PathBuf> = (0..MAX_QUEUED + 44)
            .map(|n| PathBuf::from(format!("/f/{n}")))
            .collect();
        assert_eq!(queue_files(&mut queue, files.clone()), 44);
        assert_eq!(queue.len(), MAX_QUEUED);
        assert_eq!(
            queue_files(&mut queue, files.into_iter().take(3).collect()),
            0
        );
    }
}
