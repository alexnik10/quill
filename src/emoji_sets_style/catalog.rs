//! The emoji sets Quill offers and the state line of each row in the
//! "Choose emoji set" box (tdesktop `emoji_sets_manager.cpp` `kSets`,
//! `ComputeState`, `StateDescription`).
#![deny(clippy::indexing_slicing)]

use crate::lang::{keys, tr};
use std::path::{Path, PathBuf};

/// Release of shinycake/quill the packs are attached to. A pinned tag keeps
/// what is downloaded reproducible; bump it together with the hashes.
pub const RELEASE_TAG: &str = "emoji-sets-v1";

/// Upper bound for one downloaded pack; a bigger answer is not a pack.
pub const MAX_PACK_BYTES: u64 = 32 * 1024 * 1024;

/// One emoji set. `System` draws emoji with the platform's emoji font
/// (tdesktop's built-in set); `Noto` and `Twemoji` are sprite packs Quill
/// downloads; `Custom` is a user-supplied local sprite pack zip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum EmojiSetId {
    #[default]
    System,
    Noto,
    Twemoji,
    Custom,
}

impl EmojiSetId {
    /// In the box's order (tdesktop lists the built-in set first).
    pub const ALL: [EmojiSetId; 4] = [Self::System, Self::Noto, Self::Twemoji, Self::Custom];

    /// Sets Quill downloads from its pinned GitHub release.
    pub const DOWNLOADABLE: [EmojiSetId; 2] = [Self::Noto, Self::Twemoji];

    /// The id used in file names and the saved choice.
    pub fn key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Noto => "noto",
            Self::Twemoji => "twemoji",
            Self::Custom => "custom",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|id| id.key() == key.trim())
    }

    /// The row's title. The system set is named after the platform's
    /// emoji, as tdesktop names its built-in set after the art ("Mac").
    /// For `Custom`, callers prefer the pack's own `config.json` name when
    /// present and fall back to this label.
    pub fn name(self) -> &'static str {
        match self {
            Self::System if cfg!(target_os = "macos") => "Apple",
            Self::System if cfg!(target_os = "windows") => "Segoe",
            Self::System => tr(keys::Q_MEDIA_EMOJI_SET_SYSTEM),
            Self::Noto => "Noto",
            Self::Twemoji => "Twemoji",
            Self::Custom => tr(keys::Q_MISC_CUSTOM),
        }
    }

    /// The pack's size in bytes ("Download 4.3 MB"); 0 for non-downloadable sets.
    pub fn bytes(self) -> u64 {
        match self {
            Self::System | Self::Custom => 0,
            Self::Noto => 4_477_582,
            Self::Twemoji => 3_126_471,
        }
    }

    /// SHA-256 of the pack, lowercase hex. A download that does not match
    /// is thrown away.
    pub fn sha256(self) -> &'static str {
        match self {
            Self::System | Self::Custom => "",
            Self::Noto => "5901f09e92fac8ebf905f9ff15de51e823bd590b26a9646605ee2a824a03ef92",
            Self::Twemoji => "f767bf24fb1c3dc8fb1d1a4cf884599ae2e2b4b838397d27db4ea0ade0ea9b6f",
        }
    }

    pub fn is_system(self) -> bool {
        self == Self::System
    }

    pub fn is_custom(self) -> bool {
        self == Self::Custom
    }

    pub fn is_downloadable(self) -> bool {
        matches!(self, Self::Noto | Self::Twemoji)
    }

    /// Where the pack is downloaded from (`None` for system and local custom sets).
    pub fn download_url(self) -> Option<String> {
        self.is_downloadable().then(|| {
            format!(
                "https://github.com/shinycake/quill/releases/download/{RELEASE_TAG}/emoji-set-{}.zip",
                self.key()
            )
        })
    }

    /// The art's license, shown under the list (Twemoji's CC-BY needs
    /// attribution).
    pub fn credit(self) -> Option<&'static str> {
        match self {
            Self::System | Self::Custom => None,
            Self::Noto => Some("Noto Emoji by Google, Apache License 2.0, resized by Quill"),
            Self::Twemoji => {
                Some("Twemoji by Twitter, Inc. and contributors, CC-BY 4.0, resized by Quill")
            }
        }
    }
}

/// Where downloaded sets live: `<app data>/emoji-sets/<key>/`.
pub fn sets_dir(app_root: &Path) -> PathBuf {
    app_root.join("emoji-sets")
}

pub fn set_dir(app_root: &Path, id: EmojiSetId) -> PathBuf {
    sets_dir(app_root).join(id.key())
}

const CURRENT_FILE: &str = "current";

/// The chosen set. App-wide, like tdesktop's (not per account). A missing
/// or unknown value is the system set.
pub fn load_current(app_root: &Path) -> EmojiSetId {
    std::fs::read_to_string(sets_dir(app_root).join(CURRENT_FILE))
        .ok()
        .and_then(|key| EmojiSetId::from_key(&key))
        .unwrap_or_default()
}

/// Whether a set has been saved (by the user or a completed switch).
pub fn has_saved_choice(app_root: &Path) -> bool {
    std::fs::read_to_string(sets_dir(app_root).join(CURRENT_FILE))
        .is_ok_and(|key| EmojiSetId::from_key(&key).is_some())
}

pub fn save_current(app_root: &Path, id: EmojiSetId) -> std::io::Result<()> {
    let dir = sets_dir(app_root);
    std::fs::create_dir_all(&dir)?;
    let tmp = dir.join(".current.part");
    std::fs::write(&tmp, id.key())?;
    crate::fs_retry::rename_retrying(&tmp, &dir.join(CURRENT_FILE), crate::fs_retry::LONG)
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
}

/// A row's view, rebuilt each frame (tdesktop `SetState`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetRowView {
    /// The set in use.
    Active,
    /// Downloaded, not in use.
    Ready,
    /// Not downloaded; the pack's size.
    Available(u64),
    /// Downloading: bytes so far of the total.
    Loading { done: u64, total: u64 },
    /// The last download failed; the reason.
    Failed(String),
}

impl SetRowView {
    /// tdesktop `ComputeState` with Quill's download and failure on top.
    pub fn of(
        id: EmojiSetId,
        current: EmojiSetId,
        ready: bool,
        loading: Option<(EmojiSetId, u64)>,
        failed: Option<(EmojiSetId, &str)>,
    ) -> Self {
        if id == current {
            return Self::Active;
        }
        if let Some((loading, done)) = loading
            && loading == id
        {
            return Self::Loading {
                done,
                total: id.bytes(),
            };
        }
        if id.is_system() || ready {
            return Self::Ready;
        }
        if let Some((failed, reason)) = failed
            && failed == id
        {
            return Self::Failed(reason.to_string());
        }
        Self::Available(id.bytes())
    }

    /// The status line (tdesktop `lng_emoji_set_*`).
    pub fn description(&self) -> String {
        match self {
            Self::Active => "Current set".into(),
            Self::Ready => "Downloaded".into(),
            Self::Available(bytes) => format!("Download {}", format_size(*bytes)),
            Self::Loading { done, total } => {
                let percent = if *total == 0 {
                    0
                } else {
                    (done.saturating_mul(100) / total).min(99)
                };
                format!(
                    "{percent}%, {} / {}",
                    format_size(*done),
                    format_size(*total)
                )
            }
            Self::Failed(reason) => reason.clone(),
        }
    }

    /// The status line for a specific set: local custom packs read
    /// "Installed" when ready instead of "Downloaded".
    pub fn description_for(&self, id: EmojiSetId) -> String {
        match self {
            Self::Ready if id.is_custom() => tr(keys::Q_WHATS_NEW_INSTALLED).to_string(),
            _ => self.description(),
        }
    }

    /// Clicking the row downloads or switches (tdesktop: only Ready and
    /// Available rows react).
    pub fn clickable(&self) -> bool {
        matches!(self, Self::Ready | Self::Available(_) | Self::Failed(_))
    }

    /// Fraction downloaded, for the progress bar.
    pub fn progress(&self) -> Option<f32> {
        match self {
            Self::Loading { done, total } if *total > 0 => {
                Some((*done as f64 / *total as f64).clamp(0.0, 1.0) as f32)
            }
            Self::Loading { .. } => Some(0.0),
            _ => None,
        }
    }
}

/// tdesktop `Ui::FormatSizeText` for the row: "4.2 MB", "512 KB".
pub fn format_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * 1024;
    if bytes >= MB {
        let tenths = bytes / (MB / 10);
        format!("{}.{} MB", tenths / 10, tenths % 10)
    } else if bytes >= KB {
        let tenths = bytes * 10 / KB;
        format!("{}.{} KB", tenths / 10, tenths % 10)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip_and_unknown_is_none() {
        for id in EmojiSetId::ALL {
            assert_eq!(EmojiSetId::from_key(id.key()), Some(id));
        }
        assert_eq!(EmojiSetId::from_key("joypixels"), None);
        assert_eq!(EmojiSetId::from_key("noto\n"), Some(EmojiSetId::Noto));
    }

    #[test]
    fn packs_have_a_url_size_and_hash() {
        for id in EmojiSetId::DOWNLOADABLE {
            let url = id.download_url().expect("downloadable url");
            assert!(url.starts_with("https://github.com/shinycake/quill/"));
            assert!(url.ends_with(&format!("emoji-set-{}.zip", id.key())));
            assert!(id.bytes() > 0 && id.bytes() < MAX_PACK_BYTES);
            assert_eq!(id.sha256().len(), 64);
            assert!(id.credit().is_some());
        }
        assert!(EmojiSetId::System.download_url().is_none());
        assert!(EmojiSetId::Custom.download_url().is_none());
        assert_eq!(EmojiSetId::Custom.bytes(), 0);
        assert!(EmojiSetId::Custom.sha256().is_empty());
        assert!(EmojiSetId::Custom.credit().is_none());
    }

    #[test]
    fn state_follows_tdesktop() {
        use EmojiSetId::*;
        assert_eq!(
            SetRowView::of(Noto, Noto, true, None, None),
            SetRowView::Active
        );
        assert_eq!(
            SetRowView::of(System, Noto, false, None, None),
            SetRowView::Ready
        );
        assert_eq!(
            SetRowView::of(Noto, System, true, None, None),
            SetRowView::Ready
        );
        assert_eq!(
            SetRowView::of(Twemoji, System, false, None, None),
            SetRowView::Available(Twemoji.bytes())
        );
        assert_eq!(
            SetRowView::of(Twemoji, System, false, Some((Twemoji, 10)), None),
            SetRowView::Loading {
                done: 10,
                total: Twemoji.bytes()
            }
        );
        assert_eq!(
            SetRowView::of(Twemoji, System, false, None, Some((Twemoji, "Nope."))),
            SetRowView::Failed("Nope.".into())
        );
        assert!(!SetRowView::Active.clickable());
        assert!(SetRowView::Ready.clickable());
    }

    #[test]
    fn descriptions_match_tdesktop_strings() {
        assert_eq!(SetRowView::Active.description(), "Current set");
        assert_eq!(SetRowView::Ready.description(), "Downloaded");
        assert_eq!(
            SetRowView::Ready.description_for(EmojiSetId::Custom),
            "Installed"
        );
        assert_eq!(
            SetRowView::Ready.description_for(EmojiSetId::Noto),
            "Downloaded"
        );
        assert_eq!(
            SetRowView::Available(3 * 1024 * 1024).description(),
            "Download 3.0 MB"
        );
        assert_eq!(
            SetRowView::Loading {
                done: 1024 * 1024,
                total: 4 * 1024 * 1024
            }
            .description(),
            "25%, 1.0 MB / 4.0 MB"
        );
    }

    #[test]
    fn current_set_persists() {
        let root = std::env::temp_dir().join(format!("quill-emoji-current-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(load_current(&root), EmojiSetId::System);
        save_current(&root, EmojiSetId::Twemoji).unwrap();
        assert_eq!(load_current(&root), EmojiSetId::Twemoji);
        std::fs::write(sets_dir(&root).join(CURRENT_FILE), "joypixels").unwrap();
        assert_eq!(load_current(&root), EmojiSetId::System);
        let _ = std::fs::remove_dir_all(&root);
    }
}
