//! What closing the main window does while a tray icon is up: tdesktop
//! `Core::Settings::CloseBehavior`, shown as the "When the window is
//! closed" choice in General settings.
//!
//! Windows defaults to running in the background, as the official client
//! does there: with the tray icon on, its close button always hides to the
//! tray (`MainWindow::hideNoQuit` → `minimizeToTray`). Elsewhere the
//! default stays "quit".
//!
//! On disk this is the `close_behavior` key, next to the older
//! `minimize_to_tray` boolean that builds before it read and still write.
//! A file without `close_behavior` was written before Windows got its
//! default, when "quit" was the only default there and nobody had to pick
//! it: on Windows it reads as running in the background, and elsewhere as
//! the old boolean says.

use serde::{Deserialize, Serialize};

/// tdesktop `CloseBehavior`, without "close to taskbar" (closing hides to
/// the tray or quits).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "CloseKeys", into = "CloseKeys")]
pub enum CloseBehavior {
    /// Closing hides the window; the tray icon opens it again.
    RunInBackground,
    /// Closing quits Quill.
    Quit,
}

impl Default for CloseBehavior {
    fn default() -> Self {
        Self::platform_default(cfg!(target_os = "windows"))
    }
}

impl CloseBehavior {
    /// The behavior a new install gets: Windows runs in the background,
    /// like the official client there.
    pub fn platform_default(windows: bool) -> Self {
        if windows {
            Self::RunInBackground
        } else {
            Self::Quit
        }
    }

    pub fn runs_in_background(self) -> bool {
        self == Self::RunInBackground
    }

    /// The behavior the saved keys describe on this platform.
    fn from_keys(keys: CloseKeys, windows: bool) -> Self {
        match keys.close_behavior.as_deref() {
            Some(RUN_IN_BACKGROUND) => Self::RunInBackground,
            Some(QUIT) => Self::Quit,
            // A value a newer build wrote: this build's default.
            Some(_) => Self::platform_default(windows),
            // Written before the key existed. Windows had no default of its
            // own then, so a `false` there was never a choice.
            None if windows => Self::RunInBackground,
            None => match keys.minimize_to_tray {
                Some(true) => Self::RunInBackground,
                Some(false) | None => Self::Quit,
            },
        }
    }
}

const RUN_IN_BACKGROUND: &str = "run_in_background";
const QUIT: &str = "quit";

/// The on-disk keys of a [`CloseBehavior`] (flattened into the appearance
/// prefs file). The value is read as text so one a newer build adds does
/// not fail the whole file.
#[derive(Serialize, Deserialize)]
struct CloseKeys {
    #[serde(default)]
    close_behavior: Option<String>,
    #[serde(default)]
    minimize_to_tray: Option<bool>,
}

impl From<CloseKeys> for CloseBehavior {
    fn from(keys: CloseKeys) -> Self {
        Self::from_keys(keys, cfg!(target_os = "windows"))
    }
}

impl From<CloseBehavior> for CloseKeys {
    fn from(behavior: CloseBehavior) -> Self {
        let value = match behavior {
            CloseBehavior::RunInBackground => RUN_IN_BACKGROUND,
            CloseBehavior::Quit => QUIT,
        };
        Self {
            close_behavior: Some(value.to_owned()),
            minimize_to_tray: Some(behavior.runs_in_background()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CloseBehavior, CloseKeys};

    fn read(json: &str, windows: bool) -> CloseBehavior {
        let keys: CloseKeys = serde_json::from_str(json).unwrap();
        CloseBehavior::from_keys(keys, windows)
    }

    #[test]
    fn windows_runs_in_the_background_by_default_and_elsewhere_quits() {
        assert_eq!(
            CloseBehavior::platform_default(true),
            CloseBehavior::RunInBackground
        );
        assert_eq!(CloseBehavior::platform_default(false), CloseBehavior::Quit);
        assert_eq!(read("{}", true), CloseBehavior::RunInBackground);
        assert_eq!(read("{}", false), CloseBehavior::Quit);
    }

    /// A Windows file from before the key ran in the background only if
    /// the user had picked it; its untouched `false` now gets the default.
    /// Elsewhere the old switch keeps its meaning.
    #[test]
    fn an_older_file_reads_by_platform() {
        let old_off = r#"{"minimize_to_tray":false}"#;
        let old_on = r#"{"minimize_to_tray":true}"#;
        assert_eq!(read(old_off, true), CloseBehavior::RunInBackground);
        assert_eq!(read(old_on, true), CloseBehavior::RunInBackground);
        assert_eq!(read(old_off, false), CloseBehavior::Quit);
        assert_eq!(read(old_on, false), CloseBehavior::RunInBackground);
    }

    /// Once saved, the choice holds on every platform, whatever the old
    /// switch next to it says.
    #[test]
    fn a_saved_choice_wins_over_the_default_and_the_old_switch() {
        let quit = r#"{"close_behavior":"quit","minimize_to_tray":true}"#;
        let background = r#"{"close_behavior":"run_in_background"}"#;
        for windows in [true, false] {
            assert_eq!(read(quit, windows), CloseBehavior::Quit);
            assert_eq!(read(background, windows), CloseBehavior::RunInBackground);
        }
        // A value a newer build wrote reads as the default.
        assert_eq!(
            read(r#"{"close_behavior":"to_taskbar"}"#, true),
            CloseBehavior::RunInBackground
        );
        assert_eq!(
            read(r#"{"close_behavior":"to_taskbar"}"#, false),
            CloseBehavior::Quit
        );
    }

    /// Both keys go out, so an older build reading the file keeps the
    /// choice too.
    #[test]
    fn saving_writes_the_choice_and_the_old_switch() {
        for behavior in [CloseBehavior::RunInBackground, CloseBehavior::Quit] {
            let json = serde_json::to_value(behavior).unwrap();
            assert_eq!(
                json["minimize_to_tray"],
                serde_json::Value::Bool(behavior.runs_in_background())
            );
            for windows in [true, false] {
                assert_eq!(read(&json.to_string(), windows), behavior);
            }
        }
    }
}
