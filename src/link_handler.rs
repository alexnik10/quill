//! Opt-in default handler for `tg:` links (Settings > "Open Telegram links
//! with Quill").
//!
//! Quill never claims the scheme on its own: a user who also runs Telegram
//! Desktop keeps their links. The Settings control calls [`make_default`],
//! and [`state`] tells the UI what the OS currently does.
//!
//! * macOS: `NSWorkspace setDefaultApplicationAtURL:toOpenURLsWithScheme:`
//!   (macOS 12+, the system asks the user to confirm) and
//!   `URLForApplicationToOpenURL` to read the current handler. There is no
//!   API to hand the scheme back to another app, so the UI offers a
//!   "Make default" button instead of a switch.
//! * Linux: `xdg-mime default org.shinycake.quill.desktop x-scheme-handler/tg` and
//!   `xdg-mime query default x-scheme-handler/tg`. `xdg-mime` only accepts a
//!   desktop file that exists, so a build that was never installed (an
//!   unpacked tarball, an AppImage) first gets a per-user
//!   `~/.local/share/applications/org.shinycake.quill.desktop`, written atomically like the
//!   autostart entry. An installed or packaged entry is left alone. Turning
//!   off restores nothing: xdg has no "previous" handler.
//! * Windows: per-user keys under `HKCU\Software\Classes\tg`, like
//!   tdesktop's `psRegisterCustomScheme`. Turning off removes only a
//!   registration whose command launches a Quill executable.
//!
//! Everything that decides something (parsing, the entry table, the
//! ownership rule) is pure so every platform tests it.
#![deny(clippy::indexing_slicing)]

use crate::clock::Instant;
use crate::lang::{keys, tr, tr_with};
use crate::locks::LockExt;
#[cfg(any(test, target_os = "macos"))]
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::Duration;

/// Who handles `tg:` links right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkHandlerState {
    /// This Quill (or another Quill build on Windows) is the handler.
    Ours,
    /// Another application, by display name.
    Other(String),
    /// Nothing is registered.
    Unset,
    /// This build cannot manage the handler (unbundled dev run, missing
    /// `xdg-mime`, unsupported OS). The text says why.
    Unavailable(String),
}

/// How the setting is presented.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlKind {
    /// On/off switch (Linux, Windows).
    Switch,
    /// One-way "Make default" button (macOS).
    Button,
}

/// Which control the current OS gets.
pub const fn control_kind() -> ControlKind {
    if cfg!(target_os = "macos") {
        ControlKind::Button
    } else {
        ControlKind::Switch
    }
}

/// Status line under the control. `None` is the first read still running
/// (see [`state`]): not a failure, the page shows it as checking and draws
/// again when the answer lands.
pub fn status_text(state: Option<&LinkHandlerState>) -> String {
    let Some(state) = state else {
        return tr(keys::Q_PREFS_CHECKING_THE_DEFAULT_APP).into();
    };
    match state {
        LinkHandlerState::Ours => tr(keys::Q_PREFS_DEFAULT_APP_OURS).into(),
        LinkHandlerState::Other(name) => {
            tr_with(keys::Q_PREFS_DEFAULT_APP_OTHER, &[("name", name)])
        }
        LinkHandlerState::Unset => tr(keys::Q_PREFS_DEFAULT_APP_UNSET).into(),
        LinkHandlerState::Unavailable(why) => why.clone(),
    }
}

/// What turning the setting off can and cannot do on this OS.
pub fn turn_off_note() -> &'static str {
    if cfg!(target_os = "macos") {
        tr(keys::Q_PREFS_DEFAULT_APP_TURN_OFF_MACOS)
    } else if cfg!(windows) {
        tr(keys::Q_PREFS_DEFAULT_APP_TURN_OFF_WINDOWS)
    } else {
        tr(keys::Q_PREFS_DEFAULT_APP_TURN_OFF_OTHER)
    }
}

// ---- Linux ---------------------------------------------------------------

/// The desktop file `xdg-mime` is told about (outside Flatpak, see
/// [`crate::desktop_app_id`]).
pub const LINUX_DESKTOP_FILE: &str = "org.shinycake.quill.desktop";
/// The name older installs used; still counts as ours.
const LEGACY_LINUX_DESKTOP_FILE: &str = "quill.desktop";
/// The MIME type xdg uses for the `tg` scheme.
pub const LINUX_SCHEME_MIME: &str = "x-scheme-handler/tg";

/// Arguments of the command that makes Quill the default.
pub fn linux_set_args() -> [&'static str; 3] {
    ["default", LINUX_DESKTOP_FILE, LINUX_SCHEME_MIME]
}

/// Arguments of the command that prints the current default.
pub fn linux_query_args() -> [&'static str; 3] {
    ["query", "default", LINUX_SCHEME_MIME]
}

/// Interprets `xdg-mime query default x-scheme-handler/tg` output.
pub fn parse_xdg_default(output: &str) -> LinkHandlerState {
    let name = output.lines().next().unwrap_or("").trim();
    if name.is_empty() {
        LinkHandlerState::Unset
    } else if name == LINUX_DESKTOP_FILE || name == LEGACY_LINUX_DESKTOP_FILE {
        LinkHandlerState::Ours
    } else {
        LinkHandlerState::Other(name.trim_suffix(".desktop").to_string())
    }
}

/// Where `xdg-mime` looks for `quill.desktop`: `$XDG_DATA_HOME` (default
/// `~/.local/share`) then each of `$XDG_DATA_DIRS` (default
/// `/usr/local/share:/usr/share`), each with an `applications` folder.
pub fn linux_application_dirs(
    data_home: Option<&str>,
    home: Option<&str>,
    data_dirs: Option<&str>,
) -> Vec<std::path::PathBuf> {
    use std::path::PathBuf;
    fn non_empty(v: Option<&str>) -> Option<&str> {
        v.map(str::trim).filter(|v| !v.is_empty())
    }
    let mut roots: Vec<PathBuf> = Vec::new();
    match (non_empty(data_home), non_empty(home)) {
        (Some(dir), _) => roots.push(PathBuf::from(dir)),
        (None, Some(home)) => roots.push(PathBuf::from(home).join(".local/share")),
        (None, None) => {}
    }
    let dirs = non_empty(data_dirs).unwrap_or("/usr/local/share:/usr/share");
    roots.extend(dirs.split(':').filter(|d| !d.is_empty()).map(PathBuf::from));
    roots.into_iter().map(|r| r.join("applications")).collect()
}

/// The executable a desktop entry should launch: the AppImage file when
/// running from one (the mounted binary disappears on exit), else `exe`.
pub fn linux_launch_target(exe: &std::path::Path, appimage: Option<&str>) -> std::path::PathBuf {
    match appimage.map(str::trim).filter(|a| !a.is_empty()) {
        Some(image) => std::path::PathBuf::from(image),
        None => exe.to_path_buf(),
    }
}

/// Content of the per-user `quill.desktop` that makes Quill selectable for
/// `tg:` links. `%u` receives the link; `StartupWMClass` is the window app_id
/// so the shell groups the window with its launcher and icon.
pub fn linux_desktop_entry(exe: &std::path::Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Quill\n\
         Comment=Unofficial Telegram desktop client\n\
         Exec={exec} %u\nIcon=quill\nTerminal=false\nStartupNotify=true\nStartupWMClass={wm_class}\n\
         Categories=Network;Chat;\nMimeType={LINUX_SCHEME_MIME};\nActions=classic;quit;\n\n\
         [Desktop Action classic]\nName=Start with Classic\nExec={exec} {classic}\n\n\
         [Desktop Action quit]\nName=Quit Quill\nExec={exec} --quit\nIcon=application-exit\n",
        exec = crate::autostart::desktop_exec(exe),
        classic = crate::style::start::CLASSIC_OPTION,
        wm_class = crate::desktop_app_id::DEFAULT,
    )
}

/// Makes sure `xdg-mime` has a `quill.desktop` to point at. Returns the
/// file written, or `None` when one already exists in `app_dirs` (a package
/// or `linux-install.sh` put it there) and is left untouched. The first
/// directory is the per-user one that gets the new file.
pub fn ensure_linux_desktop_entry(
    app_dirs: &[std::path::PathBuf],
    exe: &std::path::Path,
) -> std::io::Result<Option<std::path::PathBuf>> {
    if app_dirs
        .iter()
        .any(|dir| dir.join(LINUX_DESKTOP_FILE).is_file())
    {
        return Ok(None);
    }
    let Some(user_dir) = app_dirs.first() else {
        return Err(std::io::Error::other("no applications folder"));
    };
    let path = user_dir.join(LINUX_DESKTOP_FILE);
    crate::autostart::write_atomic(&path, &linux_desktop_entry(exe))?;
    Ok(Some(path))
}

// ---- Windows -------------------------------------------------------------

/// One registry value: `(subkey under HKCU\Software\Classes, value name,
/// data)`. An empty name is the key's default value.
pub type RegistryEntry = (String, &'static str, String);

/// Subkey (under `HKCU\Software\Classes`) of the `open` command.
pub const WINDOWS_COMMAND_KEY: &str = "tg\\shell\\open\\command";

/// The keys that make Windows launch `exe` for `tg:` links, with the link
/// passed after `--` so it can never be parsed as a flag.
pub fn windows_scheme_entries(exe: &str) -> Vec<RegistryEntry> {
    vec![
        ("tg".into(), "", "URL:Telegram Link".into()),
        ("tg".into(), "URL Protocol", String::new()),
        ("tg\\DefaultIcon".into(), "", format!("\"{exe}\",0")),
        (
            WINDOWS_COMMAND_KEY.into(),
            "",
            format!("\"{exe}\" -- \"%1\""),
        ),
    ]
}

/// File name of the executable named by a registry `open` command (quoted
/// or bare).
fn command_file_name(command: &str) -> String {
    let command = command.trim();
    let exe = if let Some(rest) = command.strip_prefix('"') {
        rest.split('"').next().unwrap_or("")
    } else {
        command.split_whitespace().next().unwrap_or("")
    };
    exe.replace('\\', "/")
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_string()
}

/// Whether `command` launches a Quill build (any install path), so the
/// registration is ours to refresh or remove.
pub fn is_quill_command(command: &str) -> bool {
    command_file_name(command).eq_ignore_ascii_case("quill.exe")
}

/// State from the current `open` command.
pub fn windows_state(existing_command: Option<&str>) -> LinkHandlerState {
    match existing_command.map(str::trim) {
        None | Some("") => LinkHandlerState::Unset,
        Some(command) if is_quill_command(command) => LinkHandlerState::Ours,
        Some(command) => {
            let file = command_file_name(command);
            let name = file.trim_suffix(".exe");
            LinkHandlerState::Other(if name.is_empty() {
                "another app".into()
            } else {
                name.into()
            })
        }
    }
}

// ---- macOS ---------------------------------------------------------------

/// The `.app` bundle that contains `exe` (`Quill.app/Contents/MacOS/quill`),
/// or `None` for an unbundled binary such as `cargo run`.
#[cfg(any(test, target_os = "macos"))]
pub fn app_bundle_of_exe(exe: &Path) -> Option<PathBuf> {
    exe.ancestors()
        .find(|p| p.extension().is_some_and(|e| e == "app"))
        .map(Path::to_path_buf)
}

/// State from the handler's bundle path and our own bundle.
#[cfg(any(test, target_os = "macos"))]
pub fn macos_state(handler: Option<&Path>, ours: Option<&Path>) -> LinkHandlerState {
    let Some(ours) = ours else {
        return LinkHandlerState::Unavailable(tr(keys::Q_PREFS_DEFAULT_APP_INSTALLED_ONLY).into());
    };
    match handler {
        None => LinkHandlerState::Unset,
        Some(h) if h == ours => LinkHandlerState::Ours,
        Some(h) => LinkHandlerState::Other(h.file_stem().map_or_else(
            || tr(keys::Q_PREFS_DEFAULT_APP_ANOTHER_APP).into(),
            |s| s.to_string_lossy().into_owned(),
        )),
    }
}

// ---- Platform glue -------------------------------------------------------

#[cfg(all(target_os = "macos", feature = "ui"))]
mod macos_impl {
    use super::{LinkHandlerState, app_bundle_of_exe, macos_state};
    use block2::RcBlock;
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSError, NSString, NSURL};
    use std::path::PathBuf;

    fn our_bundle() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        app_bundle_of_exe(&exe.canonicalize().unwrap_or(exe))
    }

    pub fn state() -> LinkHandlerState {
        let ours = our_bundle();
        let handler = NSURL::URLWithString(&NSString::from_str("tg://resolve"))
            .and_then(|url| NSWorkspace::sharedWorkspace().URLForApplicationToOpenURL(&url))
            .and_then(|url| url.path())
            .map(|path| PathBuf::from(path.to_string()))
            .map(|path| path.canonicalize().unwrap_or(path));
        macos_state(handler.as_deref(), ours.as_deref())
    }

    pub fn make_default() -> Result<(), String> {
        let bundle = our_bundle().ok_or_else(|| {
            crate::lang::tr(crate::lang::keys::Q_PREFS_DEFAULT_APP_INSTALLED_ONLY).to_string()
        })?;
        let app_url = NSURL::fileURLWithPath(&NSString::from_str(&bundle.to_string_lossy()));
        // The system shows its own confirmation; the result is read back by
        // `state()` afterwards, so the handler only logs a failure.
        let done = RcBlock::new(|error: *mut NSError| {
            if !error.is_null() {
                eprintln!("quill: could not set the tg: handler");
            }
        });
        NSWorkspace::sharedWorkspace()
            .setDefaultApplicationAtURL_toOpenURLsWithScheme_completionHandler(
                &app_url,
                &NSString::from_str("tg"),
                Some(&done),
            );
        Ok(())
    }
}

#[cfg(windows)]
mod windows_impl {
    use super::{LinkHandlerState, WINDOWS_COMMAND_KEY, windows_scheme_entries, windows_state};
    use crate::winreg;
    use std::io;

    const CLASSES: &str = "Software\\Classes\\";

    fn open_command() -> Option<String> {
        winreg::get_string(&format!("{CLASSES}{WINDOWS_COMMAND_KEY}"), "")
            .ok()
            .flatten()
    }

    pub fn state() -> LinkHandlerState {
        windows_state(open_command().as_deref())
    }

    pub fn make_default() -> io::Result<()> {
        let exe = std::env::current_exe()?;
        for (subkey, name, data) in windows_scheme_entries(&exe.to_string_lossy()) {
            winreg::set_string(&format!("{CLASSES}{subkey}"), name, &data)?;
        }
        Ok(())
    }

    /// Removes the registration only when it is a Quill's.
    pub fn release() -> io::Result<()> {
        if state() == LinkHandlerState::Ours {
            winreg::delete_tree(&format!("{CLASSES}tg"))?;
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
fn run_xdg_mime(args: &[&str]) -> Result<String, String> {
    let mut command = std::process::Command::new("xdg-mime");
    command.args(args);
    let out = crate::child_timeout::output_within(
        &mut command,
        crate::child_timeout::DESKTOP_QUERY_LIMIT,
    )
    .map_err(|e| {
        if crate::child_timeout::is_timeout(&e) {
            tr(keys::Q_PREFS_DEFAULT_APP_NO_ANSWER).to_string()
        } else {
            eprintln!("quill: xdg-mime is not available: {e}");
            tr(keys::Q_PREFS_DEFAULT_APP_XDG_MISSING).to_string()
        }
    })?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        eprintln!(
            "quill: xdg-mime failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
        Err(tr(keys::Q_PREFS_DEFAULT_APP_TOOL_FAILED).to_string())
    }
}

#[cfg(all(target_os = "macos", feature = "ui"))]
fn query_state() -> LinkHandlerState {
    macos_impl::state()
}

#[cfg(windows)]
fn query_state() -> LinkHandlerState {
    windows_impl::state()
}

#[cfg(target_os = "linux")]
fn query_state() -> LinkHandlerState {
    if crate::desktop_app_id::in_flatpak() {
        return flatpak_unavailable();
    }
    match run_xdg_mime(&linux_query_args()) {
        Ok(out) => parse_xdg_default(&out),
        Err(why) => LinkHandlerState::Unavailable(why),
    }
}

#[cfg(not(any(all(target_os = "macos", feature = "ui"), windows, target_os = "linux")))]
fn query_state() -> LinkHandlerState {
    LinkHandlerState::Unavailable(tr(keys::Q_PREFS_DEFAULT_APP_NOT_AVAILABLE).into())
}

const CACHE_TTL: Duration = Duration::from_secs(2);

/// The last answer: when it landed and what it said.
struct Cached {
    at: Instant,
    state: LinkHandlerState,
}

/// Called once when a background read lands (or dies).
type Waker = Box<dyn FnOnce() + Send>;

/// Where the handler read stands: nothing yet, an answer, or a read on its
/// own thread (the older answer stays to show meanwhile). The read leaves
/// `Reading` by landing its answer or, when it dies, by putting back what
/// was there as just read (or "could not read" when there was nothing). The
/// stage owns the thread it waits for.
enum Stage {
    Empty,
    /// `stale`: [`invalidate`] was called since this answer was read.
    Known {
        cached: Cached,
        stale: bool,
    },
    Reading {
        last: Option<Cached>,
        /// The one watcher to wake when the read ends.
        waker: Option<Waker>,
        /// [`invalidate`] was called while the OS was asked: the answer
        /// that lands is stale at once, whatever its age.
        invalidated: bool,
        _thread: JoinHandle<Option<()>>,
    },
}

struct Cell {
    stage: Stage,
}

impl Cell {
    const fn new() -> Self {
        Self {
            stage: Stage::Empty,
        }
    }

    fn reading(&self) -> bool {
        matches!(self.stage, Stage::Reading { .. })
    }

    /// Takes the answer a new read replaces; `None` when a read already runs
    /// (the stage is left alone) or nothing was known.
    fn take_for_read(&mut self) -> Option<Option<Cached>> {
        match std::mem::replace(&mut self.stage, Stage::Empty) {
            Stage::Reading {
                last,
                waker,
                invalidated,
                _thread,
            } => {
                self.stage = Stage::Reading {
                    last,
                    waker,
                    invalidated,
                    _thread,
                };
                None
            }
            Stage::Known { cached, .. } => Some(Some(cached)),
            Stage::Empty => Some(None),
        }
    }

    /// The read of `thread` replaces `last`.
    fn reading_on(&mut self, last: Option<Cached>, thread: JoinHandle<Option<()>>) {
        self.stage = Stage::Reading {
            last,
            waker: None,
            invalidated: false,
            _thread: thread,
        };
    }

    /// The read ended at `now` with `fresh` (`None`: it died, or never
    /// started); returns the watcher to wake.
    fn settle(
        &mut self,
        last_if_idle: Option<Cached>,
        fresh: Option<LinkHandlerState>,
        now: Instant,
    ) -> Option<Waker> {
        let (last, waker, stale) = match std::mem::replace(&mut self.stage, Stage::Empty) {
            Stage::Reading {
                last,
                waker,
                invalidated,
                ..
            } => (last, waker, invalidated),
            // No read runs (it never started): the answer taken for it.
            Stage::Empty => (last_if_idle, None, false),
            other => {
                self.stage = other;
                return None;
            }
        };
        let state = match (fresh, last) {
            (Some(state), _) => state,
            // A read that died is a read that ended: what was known stays,
            // stamped now so the page does not start another read at its
            // next draw, but after the TTL like any other answer (and an
            // `invalidate` since still makes it stale).
            (None, Some(last)) => last.state,
            (None, None) => {
                LinkHandlerState::Unavailable(tr(keys::Q_PREFS_DEFAULT_APP_TOOL_FAILED).into())
            }
        };
        self.stage = Stage::Known {
            cached: Cached { at: now, state },
            stale,
        };
        waker
    }

    /// The answer `state` was read on the caller's thread at `now` (macOS):
    /// it is as fresh as any, so it replaces what was known and settles a
    /// read in flight (which is let go), and every earlier [`invalidate`]
    /// is answered by it. Returns the watcher to wake.
    fn answered(&mut self, state: LinkHandlerState, now: Instant) -> Option<Waker> {
        let waker = match std::mem::replace(&mut self.stage, Stage::Empty) {
            Stage::Reading { waker, .. } => waker,
            Stage::Known { .. } | Stage::Empty => None,
        };
        self.stage = Stage::Known {
            cached: Cached { at: now, state },
            stale: false,
        };
        waker
    }

    /// Marks the answer, or the read in flight, stale.
    fn invalidate(&mut self) {
        match &mut self.stage {
            Stage::Empty => {}
            Stage::Known { stale, .. } => *stale = true,
            Stage::Reading { invalidated, .. } => *invalidated = true,
        }
    }

    /// The cached answer (if any) and whether it must be read again.
    fn lookup(&self) -> (Option<LinkHandlerState>, bool) {
        match &self.stage {
            Stage::Empty => (None, true),
            Stage::Known { cached, stale } => (
                Some(cached.state.clone()),
                *stale || cached.at.elapsed() >= CACHE_TTL,
            ),
            Stage::Reading { last, .. } => (last.as_ref().map(|last| last.state.clone()), false),
        }
    }
}

static CELL: Mutex<Cell> = Mutex::new(Cell::new());

/// Whether the OS read must run on the thread that asks (the UI thread).
/// macOS: `NSWorkspace` is AppKit, and Apple documents no thread-safety for
/// `URLForApplicationToOpenURL`, so it is never called from a helper thread.
const READ_ON_CALLER: bool = cfg!(target_os = "macos");

/// The current handler, cached briefly so rendering never spawns a process
/// or calls the OS per frame.
///
/// This is called while the settings page draws (on the UI thread), and
/// asking the OS can stall: `xdg-mime` on a wedged desktop, the registry on
/// Windows. So there the last answer comes back at once and a stale one is
/// read again on a thread of its own ([`refreshing`] says when the new answer
/// is in); the first call has no answer yet and returns
/// `None`. On macOS a stale answer is kept until
/// [`read_now`] (the System page opening, the re-reads after "Make default");
/// only a missing one is read here, once, so the row is never left checking.
pub fn state() -> Option<LinkHandlerState> {
    match lock_demo_pin().clone() {
        DemoPin::Off => {}
        DemoPin::Unread => return None,
        DemoPin::Is(pinned) => return Some(pinned),
    }
    let (cached, stale) = CELL.lock_or_recover().lookup();
    match cached {
        None if READ_ON_CALLER => Some(read_on_caller()),
        cached => {
            if stale && !READ_ON_CALLER {
                start_refresh();
            }
            cached
        }
    }
}

/// Asks the OS on this thread and caches the answer (macOS only, see
/// [`READ_ON_CALLER`]).
fn read_on_caller() -> LinkHandlerState {
    let fresh = query_state();
    let waker = CELL
        .lock_or_recover()
        .answered(fresh.clone(), Instant::now());
    if let Some(wake) = waker {
        wake();
    }
    fresh
}

/// Asks the OS now and caches the answer. macOS reads on the calling thread
/// (see [`READ_ON_CALLER`]), so this is for moments the user caused: the
/// System page opening, or a re-read after "Make default". Elsewhere it
/// starts a background read.
pub fn read_now() {
    if !matches!(*lock_demo_pin(), DemoPin::Off) {
        return;
    }
    if READ_ON_CALLER {
        read_on_caller();
    } else {
        invalidate();
        start_refresh();
    }
}

/// What a screenshot demo shows in place of the OS read.
#[derive(Clone)]
pub enum DemoPin {
    /// The real read.
    Off,
    /// The first read still running.
    Unread,
    /// This answer.
    Is(LinkHandlerState),
}

/// Screenshot demos: show `pin` instead of reading the OS.
pub fn demo_pin(pin: impl Into<DemoPin>) {
    *lock_demo_pin() = pin.into();
}

impl From<Option<LinkHandlerState>> for DemoPin {
    fn from(pin: Option<LinkHandlerState>) -> Self {
        match pin {
            Some(state) => DemoPin::Is(state),
            None => DemoPin::Off,
        }
    }
}

static DEMO_PIN: Mutex<DemoPin> = Mutex::new(DemoPin::Off);

fn lock_demo_pin() -> std::sync::MutexGuard<'static, DemoPin> {
    DEMO_PIN.lock_or_recover()
}

/// A background read of the handler is running.
pub fn refreshing() -> bool {
    CELL.lock_or_recover().reading()
}

/// Asks to be woken once when the background read ends (the answer landed,
/// or the read died). Returns `false`, and drops `wake`, when no read runs
/// or another watcher already waits.
pub fn wake_when_read(wake: impl FnOnce() + Send + 'static) -> bool {
    match &mut CELL.lock_or_recover().stage {
        Stage::Reading { waker, .. } if waker.is_none() => {
            *waker = Some(Box::new(wake));
            true
        }
        _ => false,
    }
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
fn start_refresh() {
    // The thread is spawned while the lock is held, so its answer cannot
    // land before the stage owns it. An `invalidate` while the OS is asked
    // marks the stage, so the answer lands stale.
    let mut cell = CELL.lock_or_recover();
    let Some(last) = cell.take_for_read() else {
        return;
    };
    let spawned = crate::thread_guard::spawn_guarded("link-handler", move || {
        let fresh = std::panic::catch_unwind(query_state).ok();
        let waker = CELL.lock_or_recover().settle(None, fresh, Instant::now());
        if let Some(wake) = waker {
            wake();
        }
    });
    match spawned {
        Ok(thread) => cell.reading_on(last, thread),
        Err(_) => {
            cell.settle(last, None, Instant::now());
        }
    }
}

/// Marks the cached answer stale so the next [`state`] asks the OS again
/// (macOS: [`state`] never asks; [`read_now`] replaces the answer).
/// The old answer stays to show meanwhile.
pub fn invalidate() {
    CELL.lock_or_recover().invalidate();
}

#[cfg(all(target_os = "macos", feature = "ui"))]
fn platform_make_default() -> Result<(), String> {
    macos_impl::make_default()
}

#[cfg(windows)]
fn platform_make_default() -> Result<(), String> {
    windows_impl::make_default().map_err(|e| {
        eprintln!("quill: could not register the tg: handler: {e}");
        tr(keys::Q_PREFS_DEFAULT_APP_COULD_NOT_REGISTER).to_string()
    })
}

/// Flatpak exports its own desktop file with the `tg` scheme and keeps
/// `xdg-mime` inside the sandbox, so the user picks the handler in their
/// desktop settings.
#[cfg(target_os = "linux")]
fn flatpak_unavailable() -> LinkHandlerState {
    LinkHandlerState::Unavailable(tr(keys::Q_PREFS_DEFAULT_APP_FLATPAK).into())
}

#[cfg(target_os = "linux")]
fn platform_make_default() -> Result<(), String> {
    if crate::desktop_app_id::in_flatpak() {
        return Err(tr(keys::Q_PREFS_DEFAULT_APP_FLATPAK).to_string());
    }
    let env = |key| std::env::var(key).ok();
    let dirs = linux_application_dirs(
        env("XDG_DATA_HOME").as_deref(),
        env("HOME").as_deref(),
        env("XDG_DATA_DIRS").as_deref(),
    );
    let exe = std::env::current_exe().map_err(|e| {
        eprintln!("quill: could not find the executable: {e}");
        tr(keys::Q_PREFS_DEFAULT_APP_COULD_NOT_FIND_QUILL).to_string()
    })?;
    let target = linux_launch_target(&exe, env("APPIMAGE").as_deref());
    ensure_linux_desktop_entry(&dirs, &target).map_err(|e| {
        eprintln!("quill: could not write the desktop entry: {e}");
        tr(keys::Q_PREFS_DEFAULT_APP_COULD_NOT_WRITE_ENTRY).to_string()
    })?;
    run_xdg_mime(&linux_set_args()).map(|_| ())
}

#[cfg(not(any(all(target_os = "macos", feature = "ui"), windows, target_os = "linux")))]
fn platform_make_default() -> Result<(), String> {
    Err(tr(keys::Q_PREFS_DEFAULT_APP_NOT_AVAILABLE).to_string())
}

/// Makes Quill the default `tg:` handler (user-initiated only).
pub fn make_default() -> Result<(), String> {
    let result = platform_make_default();
    invalidate();
    result
}

/// Removes Quill's own registration where the OS allows it (Windows); a
/// no-op elsewhere because there is no previous handler to restore.
pub fn release() -> Result<(), String> {
    #[cfg(windows)]
    let result = windows_impl::release().map_err(|e| {
        eprintln!("quill: could not remove the registration: {e}");
        tr(keys::Q_PREFS_DEFAULT_APP_COULD_NOT_REMOVE).to_string()
    });
    #[cfg(not(windows))]
    let result = Ok(());
    invalidate();
    result
}

#[cfg(test)]
mod tests {
    use super::{
        LinkHandlerState, WINDOWS_COMMAND_KEY, app_bundle_of_exe, ensure_linux_desktop_entry,
        is_quill_command, linux_application_dirs, linux_desktop_entry, linux_launch_target,
        linux_query_args, linux_set_args, macos_state, parse_xdg_default, status_text,
        windows_scheme_entries, windows_state,
    };
    use crate::clock::Instant;
    use std::path::Path;

    fn finished_thread() -> std::thread::JoinHandle<Option<()>> {
        std::thread::spawn(|| Some(()))
    }

    /// r2-05 (03-C001): a read that died is not read again at the next draw.
    #[test]
    fn a_dead_read_is_not_stale_until_its_ttl() {
        let mut cell = super::Cell::new();
        let now = Instant::now();
        let last = cell.take_for_read().expect("the first read starts");
        cell.reading_on(last, finished_thread());
        assert!(cell.take_for_read().is_none(), "one at a time");
        cell.settle(None, None, now);
        let (answer, stale) = cell.lookup();
        assert!(matches!(answer, Some(LinkHandlerState::Unavailable(_))));
        assert!(!stale, "not re-read from the next render");
        // With an older answer, a dead read keeps it.
        cell.invalidate();
        let last = cell.take_for_read().expect("read again after invalidate");
        cell.reading_on(last, finished_thread());
        cell.settle(None, Some(LinkHandlerState::Ours), now);
        let last = cell.take_for_read().expect("another read");
        cell.reading_on(last, finished_thread());
        cell.settle(None, None, now);
        let (answer, stale) = cell.lookup();
        assert_eq!(answer, Some(LinkHandlerState::Ours));
        assert!(!stale);
    }

    /// Sweep r4-04 fix 3: an answer read on the caller's thread goes through
    /// the cell's transitions: it settles a read in flight and wakes its
    /// watcher, and answers an earlier invalidate.
    #[test]
    fn an_answer_read_on_the_caller_settles_a_read_in_flight() {
        let mut cell = super::Cell::new();
        let last = cell.take_for_read().expect("a read starts");
        cell.reading_on(last, finished_thread());
        let woken = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = woken.clone();
        if let super::Stage::Reading { waker, .. } = &mut cell.stage {
            *waker = Some(Box::new(move || {
                flag.store(true, std::sync::atomic::Ordering::SeqCst)
            }));
        }
        cell.invalidate();
        let wake = cell.answered(LinkHandlerState::Ours, Instant::now());
        assert!(!cell.reading(), "the read in flight is settled");
        assert_eq!(cell.lookup(), (Some(LinkHandlerState::Ours), false));
        wake.expect("its watcher is handed back")();
        assert!(woken.load(std::sync::atomic::Ordering::SeqCst));
        // Over a known answer marked stale: fresh again.
        cell.invalidate();
        assert_eq!(cell.lookup(), (Some(LinkHandlerState::Ours), true));
        assert!(
            cell.answered(LinkHandlerState::Unset, Instant::now())
                .is_none()
        );
        assert_eq!(cell.lookup(), (Some(LinkHandlerState::Unset), false));
    }

    #[test]
    fn nothing_cached_is_stale_and_has_no_answer() {
        assert_eq!(super::Cell::new().lookup(), (None, true));
    }

    #[test]
    fn an_invalidate_makes_the_answer_and_the_read_in_flight_stale() {
        let mut cell = super::Cell::new();
        let last = cell.take_for_read().expect("a read starts");
        cell.reading_on(last, finished_thread());
        cell.settle(None, Some(LinkHandlerState::Unset), Instant::now());
        assert_eq!(cell.lookup(), (Some(LinkHandlerState::Unset), false));
        cell.invalidate();
        assert_eq!(cell.lookup(), (Some(LinkHandlerState::Unset), true));
        // An invalidate while the OS is asked: the answer lands stale, and
        // the next one, read after it, is not.
        let last = cell.take_for_read().expect("a read starts");
        cell.reading_on(last, finished_thread());
        cell.invalidate();
        cell.settle(None, Some(LinkHandlerState::Ours), Instant::now());
        assert_eq!(cell.lookup(), (Some(LinkHandlerState::Ours), true));
        let last = cell.take_for_read().expect("read again");
        cell.reading_on(last, finished_thread());
        cell.settle(None, Some(LinkHandlerState::Ours), Instant::now());
        assert_eq!(cell.lookup(), (Some(LinkHandlerState::Ours), false));
    }

    #[test]
    fn the_first_read_is_checking_not_a_failure() {
        let text = status_text(None);
        assert!(!text.is_empty());
        assert_ne!(
            status_text(None),
            status_text(Some(&LinkHandlerState::Unavailable(String::new())))
        );
    }

    #[test]
    fn xdg_output_maps_to_state() {
        assert_eq!(
            parse_xdg_default("org.shinycake.quill.desktop\n"),
            LinkHandlerState::Ours
        );
        // Older installs registered the previous file name.
        assert_eq!(parse_xdg_default("quill.desktop\n"), LinkHandlerState::Ours);
        assert_eq!(parse_xdg_default("\n"), LinkHandlerState::Unset);
        assert_eq!(parse_xdg_default(""), LinkHandlerState::Unset);
        assert_eq!(
            parse_xdg_default("org.telegram.desktop.desktop\n"),
            LinkHandlerState::Other("org.telegram.desktop".into())
        );
    }

    #[test]
    fn xdg_commands_target_the_tg_scheme() {
        assert_eq!(
            linux_set_args(),
            [
                "default",
                "org.shinycake.quill.desktop",
                "x-scheme-handler/tg"
            ]
        );
        assert_eq!(
            linux_query_args(),
            ["query", "default", "x-scheme-handler/tg"]
        );
    }

    #[test]
    fn entries_launch_the_exe_with_the_link_after_a_separator() {
        let entries = windows_scheme_entries(r"C:\Apps\Quill\quill.exe");
        let command = entries
            .iter()
            .find(|(key, _, _)| key == WINDOWS_COMMAND_KEY)
            .unwrap();
        assert_eq!(command.2, r#""C:\Apps\Quill\quill.exe" -- "%1""#);
        assert!(
            entries
                .iter()
                .any(|(k, n, _)| k == "tg" && *n == "URL Protocol")
        );
        let icon = entries
            .iter()
            .find(|(k, _, _)| k == "tg\\DefaultIcon")
            .unwrap();
        assert_eq!(icon.2, r#""C:\Apps\Quill\quill.exe",0"#);
    }

    #[test]
    fn windows_ownership_is_by_executable_name() {
        assert!(is_quill_command(r#""C:\old\Quill\quill.exe" -- "%1""#));
        assert!(is_quill_command(r#""D:\Apps\QUILL.EXE" -- "%1""#));
        assert!(!is_quill_command(
            r#""C:\Telegram Desktop\Telegram.exe" -- "%1""#
        ));
        assert!(!is_quill_command(r#""C:\Tools\quill-helper.exe" "%1""#));
        assert_eq!(windows_state(None), LinkHandlerState::Unset);
        assert_eq!(windows_state(Some("  ")), LinkHandlerState::Unset);
        assert_eq!(
            windows_state(Some(r#""C:\Apps\Quill\quill.exe" -- "%1""#)),
            LinkHandlerState::Ours
        );
        assert_eq!(
            windows_state(Some(r#""C:\Telegram Desktop\Telegram.exe" -- "%1""#)),
            LinkHandlerState::Other("Telegram".into())
        );
    }

    #[test]
    fn macos_state_compares_bundles() {
        let ours = Path::new("/Applications/Quill.app");
        assert_eq!(
            app_bundle_of_exe(Path::new("/Applications/Quill.app/Contents/MacOS/quill")),
            Some(ours.to_path_buf())
        );
        assert_eq!(
            app_bundle_of_exe(Path::new("/tmp/target/debug/quill")),
            None
        );
        assert_eq!(macos_state(Some(ours), Some(ours)), LinkHandlerState::Ours);
        assert_eq!(
            macos_state(Some(Path::new("/Applications/Telegram.app")), Some(ours)),
            LinkHandlerState::Other("Telegram".into())
        );
        assert_eq!(macos_state(None, Some(ours)), LinkHandlerState::Unset);
        assert!(matches!(
            macos_state(Some(ours), None),
            LinkHandlerState::Unavailable(_)
        ));
    }

    #[test]
    fn status_text_names_the_current_handler() {
        assert!(status_text(Some(&LinkHandlerState::Ours)).contains("Quill is the default"));
        assert!(
            status_text(Some(&LinkHandlerState::Other("Telegram".into()))).contains("Telegram")
        );
    }

    #[test]
    fn application_dirs_follow_the_xdg_defaults() {
        let dirs = linux_application_dirs(None, Some("/home/a"), None);
        assert_eq!(
            dirs,
            [
                "/home/a/.local/share/applications",
                "/usr/local/share/applications",
                "/usr/share/applications"
            ]
            .map(Path::new)
        );
        let dirs =
            linux_application_dirs(Some("/data"), Some("/home/a"), Some("/opt/s::/usr/share"));
        assert_eq!(
            dirs,
            [
                "/data/applications",
                "/opt/s/applications",
                "/usr/share/applications"
            ]
            .map(Path::new)
        );
        // An empty variable counts as unset, per the XDG spec.
        let dirs = linux_application_dirs(Some(""), Some("/home/a"), Some(""));
        assert_eq!(dirs[0], Path::new("/home/a/.local/share/applications"));
    }

    #[test]
    fn desktop_entry_advertises_the_scheme_and_quotes_the_path() {
        let plain = linux_desktop_entry(Path::new("/opt/quill/quill"));
        assert!(plain.contains("Exec=/opt/quill/quill %u\n"));
        assert!(plain.contains("MimeType=x-scheme-handler/tg;\n"));
        // tdesktop's desktop entry offers "Quit Telegram" (`-quit`).
        assert!(plain.contains("Actions=classic;quit;\n"));
        assert!(plain.contains(
            "[Desktop Action classic]\nName=Start with Classic\nExec=/opt/quill/quill --start-classic\n"
        ));
        assert!(
            plain
                .contains("[Desktop Action quit]\nName=Quit Quill\nExec=/opt/quill/quill --quit\n")
        );
        assert!(plain.starts_with("[Desktop Entry]\nType=Application\n"));
        assert!(plain.contains("StartupNotify=true\n"));
        assert!(plain.contains("StartupWMClass=org.shinycake.quill\n"));
        let spaced = linux_desktop_entry(Path::new("/home/a b/Quill/quill"));
        assert!(spaced.contains("Exec=\"/home/a b/Quill/quill\" %u\n"));
    }

    #[test]
    fn appimage_path_wins_over_the_mounted_binary() {
        let exe = Path::new("/tmp/.mount_Quill/usr/bin/quill");
        assert_eq!(
            linux_launch_target(exe, Some("/home/a/Quill.AppImage")),
            Path::new("/home/a/Quill.AppImage")
        );
        assert_eq!(linux_launch_target(exe, Some(" ")), exe);
        assert_eq!(linux_launch_target(exe, None), exe);
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("quill-link-handler-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn missing_desktop_entry_is_written_to_the_user_folder() {
        let root = temp_dir("write");
        let user = root.join("home/applications");
        let system = root.join("sys/applications");
        let exe = Path::new("/opt/quill/quill");
        let written = ensure_linux_desktop_entry(&[user.clone(), system], exe)
            .unwrap()
            .expect("written");
        assert_eq!(written, user.join("org.shinycake.quill.desktop"));
        let content = std::fs::read_to_string(&written).unwrap();
        assert_eq!(content, linux_desktop_entry(exe));
        // No temp file is left next to it.
        let names: Vec<_> = std::fs::read_dir(&user)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["org.shinycake.quill.desktop"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn installed_desktop_entry_is_left_alone() {
        let root = temp_dir("keep");
        let user = root.join("home/applications");
        let system = root.join("sys/applications");
        std::fs::create_dir_all(&system).unwrap();
        std::fs::write(system.join("org.shinycake.quill.desktop"), "packaged").unwrap();
        let out = ensure_linux_desktop_entry(&[user.clone(), system], Path::new("/x/quill"));
        assert_eq!(out.unwrap(), None);
        assert!(!user.exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod packaged_entry_tests {
    use super::LINUX_DESKTOP_FILE;

    const SHIPPED: &str = include_str!("../assets/org.shinycake.quill.desktop");

    /// The window app_id (src/main.rs, chat_window/view.rs) must equal the
    /// desktop file id and StartupWMClass or GNOME/KDE cannot group the
    /// window with its launcher and icon.
    #[test]
    fn shipped_desktop_file_matches_the_window_app_id() {
        let app_id = LINUX_DESKTOP_FILE.trim_end_matches(".desktop");
        assert_eq!(app_id, crate::desktop_app_id::DEFAULT);
        // lines(): a Windows checkout may have CRLF line ends.
        let wm_class = format!("StartupWMClass={app_id}");
        assert!(SHIPPED.lines().any(|line| line.trim_end() == wm_class));
        assert!(
            SHIPPED
                .lines()
                .any(|line| line.trim_end() == "StartupNotify=true")
        );
        assert!(SHIPPED.contains("MimeType=x-scheme-handler/tg;"));
    }
}
