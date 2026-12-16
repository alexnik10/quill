//! The `quill` command: a name on the user's PATH for Quill's executable,
//! so `quill agent …` and `quill mcp` work in any terminal. Quill's own
//! installers put the app where shells don't look (an app bundle on macOS,
//! `%LOCALAPPDATA%\Programs\Quill` on Windows), so without this a bare
//! `quill agent --help` is "command not found".
//!
//! - macOS: a link at `/usr/local/bin/quill` (in `/etc/paths`, so every
//!   shell has it). That folder usually belongs to root, so the install asks
//!   for an administrator password through macOS's own dialog. The Homebrew
//!   cask's `/opt/homebrew/bin/quill` counts as installed.
//! - Linux (experimental): a link at `~/.local/bin/quill`, no password.
//! - Windows (experimental): Quill's folder joins the user's PATH, so
//!   `quill-cli` (the console helper beside `quill.exe`) runs anywhere.
//! - Flatpak: the exported launcher is already the command.
//!
//! The Settings page and `quill agent install-command` both use
//! [`state`] and [`install`].

use std::path::{Path, PathBuf};

#[cfg(not(any(unix, windows)))]
mod platform {
    use super::{CommandState, Installed, Unavailable};
    use std::path::Path;

    pub(super) fn state(_exe: &Path) -> CommandState {
        CommandState::Unavailable(Unavailable::NoExecutable)
    }

    pub(super) fn link_as_admin(_link: &Path, _target: &Path) -> Result<Installed, String> {
        Err("Installing the quill command is unavailable on this platform.".into())
    }

    pub(super) fn add_to_user_path(_dir: &Path) -> Result<(), String> {
        Err("Installing the quill command is unavailable on this platform.".into())
    }
}

/// Where the command stands on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandState {
    /// `at` runs this Quill.
    Installed { at: PathBuf },
    /// Nothing is there yet; [`install`] adds it.
    Missing(Plan),
    /// `at` is a link Quill made for another copy of Quill (an old or moved
    /// app, `runs`); [`install`] points it here.
    Stale { plan: Plan, runs: PathBuf },
    /// Something that isn't Quill's link sits at `at`; Quill leaves it alone.
    Taken { at: PathBuf },
    /// The command can't be added from here.
    Unavailable(Unavailable),
}

/// What [`install`] does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// A symbolic link `link` → `target`. `admin`: the folder isn't
    /// writable, so macOS asks for an administrator password.
    /// `folder_on_path`: whether shells already search `link`'s folder.
    Link {
        link: PathBuf,
        target: PathBuf,
        admin: bool,
        folder_on_path: bool,
    },
    /// Add `dir` to the user's PATH (Windows).
    UserPath { dir: PathBuf },
}

/// Why there is nothing to install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unavailable {
    /// Quill could not find its own executable.
    NoExecutable,
    /// macOS runs this copy from a temporary place (opened from Downloads
    /// or a disk image); a link to it would break on the next launch.
    Translocated,
    /// Flatpak exports its launcher; `command` runs Quill from a terminal.
    Flatpak { command: String },
}

/// The command a terminal types: `quill-cli` on Windows (the console
/// helper that waits and passes the exit code on), `quill` elsewhere.
pub const fn name() -> &'static str {
    if cfg!(windows) { "quill-cli" } else { "quill" }
}

/// What a link-based system sees at the link's place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    Nothing,
    /// A symbolic link to `to` (as written in the link).
    Link {
        to: PathBuf,
    },
    /// A file or folder that isn't a link.
    Other,
}

/// The command's state from what is on disk. `existing`: every `quill`
/// shells may already find, resolved (`/opt/homebrew/bin/quill` from the
/// Homebrew cask, `/usr/bin/quill` from the AUR package...).
pub fn judge(
    target: &Path,
    existing: &[(PathBuf, PathBuf)],
    link: &Path,
    found: &Found,
    admin: bool,
    folder_on_path: bool,
) -> CommandState {
    if let Some((at, _)) = existing.iter().find(|(_, runs)| runs == target) {
        return CommandState::Installed { at: at.clone() };
    }
    let plan = Plan::Link {
        link: link.to_path_buf(),
        target: target.to_path_buf(),
        admin,
        folder_on_path,
    };
    match found {
        Found::Nothing => CommandState::Missing(plan),
        Found::Link { to } if is_quill_target(to) => CommandState::Stale {
            plan,
            runs: to.clone(),
        },
        Found::Link { .. } | Found::Other => CommandState::Taken {
            at: link.to_path_buf(),
        },
    }
}

/// Whether a link's target is a Quill executable, so replacing the link
/// replaces only Quill: an app bundle's `Contents/MacOS/quill`, or a
/// `quill` in a folder named for Quill (`~/.local/opt/quill`,
/// `/usr/lib/quill`), or a Quill AppImage. Another program that happens to
/// be called quill is left alone.
pub fn is_quill_target(to: &Path) -> bool {
    let text = to.to_string_lossy();
    if text.contains(".app/Contents/MacOS/quill") {
        return true;
    }
    let file = to
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if file.starts_with("quill") && file.ends_with(".appimage") {
        return true;
    }
    let parent = to
        .parent()
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    file == "quill" && parent.starts_with("quill")
}

/// The command's state on this computer.
pub fn state() -> CommandState {
    if let Some(command) = flatpak_command() {
        return CommandState::Unavailable(Unavailable::Flatpak { command });
    }
    let Some(exe) = crate::agent::link::executable() else {
        return CommandState::Unavailable(Unavailable::NoExecutable);
    };
    if super::connect::translocated(&exe.to_string_lossy()) {
        return CommandState::Unavailable(Unavailable::Translocated);
    }
    platform::state(&exe)
}

fn flatpak_command() -> Option<String> {
    let launcher = crate::desktop_app_id::flatpak_launcher()?;
    Some(
        launcher
            .file_name()
            .map_or_else(|| launcher.clone().into(), |name| name.to_owned())
            .to_string_lossy()
            .into_owned(),
    )
}

/// The `quill_status` line and data on how to run Quill from a terminal:
/// the executable's full path, and the short command when it is installed.
pub fn status() -> (String, serde_json::Value) {
    let exe =
        crate::agent::link::shown_executable().map(|path| path.to_string_lossy().into_owned());
    let (line, installed_at) = match state() {
        CommandState::Installed { at } => (
            format!(
                "Command line: `{} agent …` works in a terminal ({} runs this Quill).",
                name(),
                at.display()
            ),
            Some(at.to_string_lossy().into_owned()),
        ),
        CommandState::Unavailable(Unavailable::Flatpak { command }) => (
            format!("Command line: `{command} agent …` (Flatpak)."),
            None,
        ),
        _ => (
            format!(
                "Command line: the `{}` command is not installed, so run Quill by its full path: {} agent …. `{} agent install-command` installs it (ask the user first).",
                name(),
                exe.as_deref().unwrap_or("quill"),
                exe.as_deref().unwrap_or("quill"),
            ),
            None,
        ),
    };
    let data = serde_json::json!({
        "executable": exe,
        "command": name(),
        "installed_at": installed_at,
    });
    (line, data)
}

/// How an install went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Installed {
    /// The command is in place.
    Done,
    /// The user closed the password dialog.
    Cancelled,
}

/// Carry out `plan`. Blocks while macOS shows its password dialog, so the
/// UI runs it off the main thread. Errors are sentences for the user.
pub fn install(plan: &Plan) -> Result<Installed, String> {
    match plan {
        Plan::Link {
            link,
            target,
            admin,
            ..
        } => {
            if *admin {
                platform::link_as_admin(link, target)
            } else {
                link_as_user(link, target).map(|()| Installed::Done)
            }
        }
        Plan::UserPath { dir } => platform::add_to_user_path(dir).map(|()| Installed::Done),
    }
}

/// Put a link at `link` to `target`, replacing an old link (never a file):
/// the new link is made beside it and renamed over it, so `quill` is never
/// missing in between.
#[cfg(unix)]
fn link_as_user(link: &Path, target: &Path) -> Result<(), String> {
    let folder = link
        .parent()
        .ok_or_else(|| format!("{} has no folder.", link.display()))?;
    std::fs::create_dir_all(folder)
        .map_err(|e| format!("Could not create {} ({e}).", folder.display()))?;
    if std::fs::symlink_metadata(link).is_ok_and(|meta| !meta.file_type().is_symlink()) {
        return Err(format!(
            "{} is another program, so Quill left it alone.",
            link.display()
        ));
    }
    let staged = folder.join(format!(".quill-link-{}", std::process::id()));
    let _ = std::fs::remove_file(&staged);
    std::os::unix::fs::symlink(target, &staged)
        .map_err(|e| format!("Could not write to {} ({e}).", folder.display()))?;
    std::fs::rename(&staged, link).map_err(|e| {
        let _ = std::fs::remove_file(&staged);
        format!("Could not write {} ({e}).", link.display())
    })
}

#[cfg(not(unix))]
fn link_as_user(link: &Path, _: &Path) -> Result<(), String> {
    Err(format!("Quill can't make {} here.", link.display()))
}

/// The line to type in a terminal that does what `plan` does, for when the
/// install can't run here (no password dialog over SSH).
pub fn manual_line(plan: &Plan) -> String {
    match plan {
        Plan::Link {
            link,
            target,
            admin,
            ..
        } => {
            let quote = |path: &Path| super::connect::posix_quote(&path.to_string_lossy());
            let folder = link.parent().unwrap_or(link);
            let sudo = if *admin { "sudo " } else { "" };
            format!(
                "{sudo}mkdir -p {} && {sudo}ln -sfn {} {}",
                quote(folder),
                quote(target),
                quote(link)
            )
        }
        Plan::UserPath { dir } => format!(
            "[Environment]::SetEnvironmentVariable('Path', [Environment]::GetEnvironmentVariable('Path', 'User') + ';{}', 'User')",
            dir.display().to_string().replace('\'', "''")
        ),
    }
}

/// Whether `dir` is one of the folders in a PATH-style `list`.
pub fn path_has(list: &str, dir: &Path, windows: bool) -> bool {
    let separator = if windows { ';' } else { ':' };
    let normal = |text: &str| {
        let trimmed = text.trim().trim_end_matches(['/', '\\']).to_string();
        if windows {
            trimmed.to_lowercase()
        } else {
            trimmed
        }
    };
    let want = normal(&dir.to_string_lossy());
    !want.is_empty() && list.split(separator).any(|entry| normal(entry) == want)
}

#[cfg(target_os = "macos")]
mod platform {
    use super::{CommandState, Installed, judge};
    use std::path::{Path, PathBuf};

    /// In `/etc/paths`, so Terminal, iTerm, zsh, bash and fish all search it.
    const LINK: &str = "/usr/local/bin/quill";
    /// Where the Homebrew cask links `quill` on Apple Silicon.
    const HOMEBREW: &str = "/opt/homebrew/bin/quill";

    pub fn state(exe: &Path) -> CommandState {
        let target = std::fs::canonicalize(exe).unwrap_or_else(|_| exe.to_path_buf());
        let existing: Vec<(PathBuf, PathBuf)> = [LINK, HOMEBREW]
            .into_iter()
            .filter_map(|at| Some((PathBuf::from(at), std::fs::canonicalize(at).ok()?)))
            .collect();
        let link = Path::new(LINK);
        let folder = link.parent().unwrap_or(link);
        judge(
            &target,
            &existing,
            link,
            &super::found(link),
            !super::writable(folder),
            true,
        )
    }

    /// Make the link through macOS's administrator dialog
    /// (`do shell script … with administrator privileges`), the way apps
    /// install their command-line tools.
    pub fn link_as_admin(link: &Path, target: &Path) -> Result<Installed, String> {
        run_script(link, target, true)
    }

    /// Run the link's shell line through `osascript`, as an administrator
    /// when `admin` (tests run it without, on a scratch folder).
    pub(super) fn run_script(link: &Path, target: &Path, admin: bool) -> Result<Installed, String> {
        let quote = |path: &Path| super::super::connect::posix_quote(&path.to_string_lossy());
        let folder = link.parent().unwrap_or(link);
        // Only replace a link: a file there is another program.
        let shell = format!(
            "/bin/mkdir -p {folder} && if [ -e {link} ] && [ ! -L {link} ]; then exit 3; fi && /bin/ln -sfn {target} {link}",
            folder = quote(folder),
            link = quote(link),
            target = quote(target),
        );
        let applescript = |text: &str| text.replace('\\', "\\\\").replace('"', "\\\"");
        let mut script = format!("do shell script \"{}\"", applescript(&shell));
        if admin {
            script.push_str(&format!(
                " with prompt \"{}\" with administrator privileges",
                applescript(crate::lang::tr(
                    crate::lang::keys::Q_AGENT_COMMAND_ADMIN_PROMPT
                )),
            ));
        }
        let output = std::process::Command::new("/usr/bin/osascript")
            .args(["-e", &script])
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| format!("Could not ask for your password ({e})."))?;
        if output.status.success() {
            return Ok(Installed::Done);
        }
        let error = String::from_utf8_lossy(&output.stderr);
        // -128: the user pressed Cancel.
        if error.contains("(-128)") {
            return Ok(Installed::Cancelled);
        }
        if error.contains("(3)") {
            return Err(format!(
                "{} is another program, so Quill left it alone.",
                link.display()
            ));
        }
        Err(format!(
            "Could not write {} ({}).",
            link.display(),
            error.trim()
        ))
    }

    pub fn add_to_user_path(_: &Path) -> Result<(), String> {
        Err("PATH is changed only on Windows.".into())
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod platform {
    use super::{CommandState, Installed, judge, path_has};
    use std::path::{Path, PathBuf};

    pub fn state(exe: &Path) -> CommandState {
        let target = std::fs::canonicalize(exe).unwrap_or_else(|_| exe.to_path_buf());
        let path = std::env::var("PATH").unwrap_or_default();
        let existing: Vec<(PathBuf, PathBuf)> = std::env::split_paths(&path)
            .map(|dir| dir.join("quill"))
            .filter_map(|at| {
                let runs = std::fs::canonicalize(&at).ok()?;
                Some((at, runs))
            })
            .collect();
        let Some(home) = std::env::var_os("HOME").filter(|home| !home.is_empty()) else {
            return CommandState::Unavailable(super::Unavailable::NoExecutable);
        };
        let folder = PathBuf::from(home).join(".local/bin");
        let link = folder.join("quill");
        let on_path = path_has(&path, &folder, false);
        judge(
            &target,
            &existing,
            &link,
            &super::found(&link),
            false,
            on_path,
        )
    }

    pub fn link_as_admin(link: &Path, target: &Path) -> Result<Installed, String> {
        super::link_as_user(link, target).map(|()| Installed::Done)
    }

    pub fn add_to_user_path(_: &Path) -> Result<(), String> {
        Err("PATH is changed only on Windows.".into())
    }
}

#[cfg(windows)]
mod platform {
    use super::{CommandState, Installed, Plan, path_has};
    use std::path::Path;

    const ENVIRONMENT: &str = "Environment";

    pub fn state(exe: &Path) -> CommandState {
        let Some(dir) = exe.parent() else {
            return CommandState::Unavailable(super::Unavailable::NoExecutable);
        };
        let user = crate::winreg::get_expand_string(ENVIRONMENT, "Path")
            .ok()
            .flatten()
            .unwrap_or_default();
        let process = std::env::var("PATH").unwrap_or_default();
        if path_has(&user, dir, true) || path_has(&process, dir, true) {
            return CommandState::Installed {
                at: dir.join("quill-cli.exe"),
            };
        }
        CommandState::Missing(Plan::UserPath {
            dir: dir.to_path_buf(),
        })
    }

    pub fn link_as_admin(link: &Path, _: &Path) -> Result<Installed, String> {
        Err(format!("Quill can't make {} here.", link.display()))
    }

    /// Append `dir` to `HKCU\Environment\Path`, kept `REG_EXPAND_SZ` and
    /// unexpanded so entries like `%USERPROFILE%\bin` survive, then tell
    /// running programs (Explorer, new terminals) that it changed.
    pub fn add_to_user_path(dir: &Path) -> Result<(), String> {
        let current = crate::winreg::get_expand_string(ENVIRONMENT, "Path")
            .map_err(|e| format!("Could not read your PATH ({e})."))?
            .unwrap_or_default();
        if path_has(&current, dir, true) {
            return Ok(());
        }
        let dir = dir.to_string_lossy();
        let joined = match current.trim_end_matches(';') {
            "" => dir.into_owned(),
            rest => format!("{rest};{dir}"),
        };
        crate::winreg::set_expand_string(ENVIRONMENT, "Path", &joined)
            .map_err(|e| format!("Could not change your PATH ({e})."))?;
        crate::winreg::announce_environment_change();
        Ok(())
    }
}

/// What sits at `link`.
#[cfg(unix)]
fn found(link: &Path) -> Found {
    match std::fs::symlink_metadata(link) {
        Err(_) => Found::Nothing,
        Ok(meta) if meta.file_type().is_symlink() => match std::fs::read_link(link) {
            Ok(to) => Found::Link { to },
            Err(_) => Found::Other,
        },
        Ok(_) => Found::Other,
    }
}

/// Whether this user can make files in `folder` (it exists and the
/// permission bits allow it).
#[cfg(target_os = "macos")]
fn writable(folder: &Path) -> bool {
    let Ok(c_path) = std::ffi::CString::new(folder.as_os_str().as_encoded_bytes()) else {
        return false;
    };
    // SAFETY: `c_path` is a live NUL-terminated string.
    unsafe { libc::access(c_path.as_ptr(), libc::W_OK | libc::X_OK) == 0 }
}

/// `quill agent install-command [--print]`.
pub(super) fn run(
    global: &super::Global,
    args: &[String],
) -> Result<super::Output, super::Failure> {
    use super::{Exit, Failure, Output};
    let mut print = false;
    for arg in args {
        match arg.as_str() {
            "--print" => print = true,
            other => {
                return Err(Failure::new(
                    Exit::Usage,
                    format!(
                        "install-command has no option {other}. See quill agent help install-command."
                    ),
                ));
            }
        }
    }
    let name = name();
    let done = |at: &Path, note: &str| {
        let text = format!(
            "{} runs this Quill. Open a new terminal and type: {name} agent --help{note}",
            at.display()
        );
        if global.json {
            Output::Json(serde_json::json!({ "installed": at.to_string_lossy(), "command": name }))
        } else {
            Output::Text(format!("{text}\n"))
        }
    };
    let plan = match state() {
        CommandState::Installed { at } => return Ok(done(&at, "")),
        CommandState::Missing(plan) | CommandState::Stale { plan, .. } => plan,
        CommandState::Taken { at } => {
            return Err(Failure::new(
                Exit::LocalFile,
                format!(
                    "{} is another program, so Quill left it alone. Run Quill by its full path instead.",
                    at.display()
                ),
            ));
        }
        CommandState::Unavailable(Unavailable::Flatpak { command }) => {
            return Err(Failure::new(
                Exit::LocalFile,
                format!(
                    "Quill runs in Flatpak, so the command is already there: {command} agent --help"
                ),
            ));
        }
        CommandState::Unavailable(Unavailable::Translocated) => {
            return Err(Failure::new(
                Exit::LocalFile,
                "Quill is running from a temporary copy (opened from Downloads or a disk image). Move Quill to /Applications, open it once, then run this again.",
            ));
        }
        CommandState::Unavailable(Unavailable::NoExecutable) => {
            return Err(Failure::new(
                Exit::LocalFile,
                "Could not find Quill's own program file.",
            ));
        }
    };
    let manual = manual_line(&plan);
    if print {
        return Ok(Output::Text(format!("{manual}\n")));
    }
    let (at, note) = match &plan {
        Plan::Link {
            link,
            folder_on_path,
            ..
        } => {
            let folder = link.parent().unwrap_or(link).display().to_string();
            let note = if *folder_on_path {
                String::new()
            } else {
                format!("\nYour PATH doesn't include {folder} yet; add it in your shell's profile.")
            };
            (link.clone(), note)
        }
        Plan::UserPath { dir } => (dir.join("quill-cli.exe"), String::new()),
    };
    match install(&plan) {
        Ok(Installed::Done) => Ok(done(&at, &note)),
        Ok(Installed::Cancelled) => Err(Failure::new(
            Exit::LocalFile,
            format!("Cancelled. To install it yourself, run:\n  {manual}"),
        )),
        Err(err) => Err(Failure::new(
            Exit::LocalFile,
            format!("{err} To install it yourself, run:\n  {manual}"),
        )),
    }
}

#[cfg(test)]
#[path = "command_tests.rs"]
mod tests;
