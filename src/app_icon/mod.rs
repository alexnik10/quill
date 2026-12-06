//! The app icon (Settings › Appearance › App icon), like Telegram for
//! macOS's alternative icons: Quill's own icon, one of its recoloured
//! variants, or a picture the person chose, shown on the taskbar, the Dock
//! and the window frame.
//!
//! One stored choice, [`AppIcon`] in `AppearancePrefs::app_icon` (with the
//! custom picture's file in `app_icon_custom`, see [`custom`]), and one
//! step, [`apply`], that shows it on every platform that allows a running
//! app to change its icon:
//! - Windows: the Quill windows' class icon (so windows opened later get
//!   it too) and `WM_SETICON` on each open window, which is what the
//!   taskbar and Alt-Tab show. A pinned taskbar button keeps the icon of
//!   its shortcut until Quill runs.
//! - macOS: `NSApplication.applicationIconImage`, the Dock icon while Quill
//!   runs; the bundle's icon is shown again for Classic. It lasts only as
//!   long as the process, so it is applied at every launch.
//! - Linux on X11: the `_NET_WM_ICON` property of the main window. Wayland
//!   has no way for a client to change its icon: the desktop file's icon
//!   stays.
//!
//! The variants are made by `tools/app-icons/make_variants.py` from the
//! Classic artwork.
#![deny(clippy::indexing_slicing)]

use serde::{Deserialize, Serialize};
use std::path::Path;

/// Maximum size read from an already-imported custom PNG on disk.
const MAX_STORED_BYTES: u64 = 8 * 1024 * 1024;

pub mod custom;
#[cfg(all(target_os = "macos", feature = "ui"))]
mod mac;
#[cfg(windows)]
pub(crate) mod win;
#[cfg(all(target_os = "linux", feature = "ui"))]
mod x11;

/// The icon chosen. Classic is the default, so a settings file written
/// before the choice existed loads as Classic.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppIcon {
    #[default]
    Classic,
    Midnight,
    Sunset,
    Mint,
    Violet,
    /// The picture in `AppearancePrefs::app_icon_custom`.
    Custom,
}

impl AppIcon {
    /// The icons Quill ships, in the order Settings shows them (the Custom
    /// tile comes after them).
    pub const BUILT_IN: [AppIcon; 5] = [
        AppIcon::Classic,
        AppIcon::Midnight,
        AppIcon::Sunset,
        AppIcon::Mint,
        AppIcon::Violet,
    ];

    /// The stored name.
    pub fn id(self) -> &'static str {
        match self {
            AppIcon::Classic => "classic",
            AppIcon::Midnight => "midnight",
            AppIcon::Sunset => "sunset",
            AppIcon::Mint => "mint",
            AppIcon::Violet => "violet",
            AppIcon::Custom => "custom",
        }
    }

    /// A stored name, in any case, with spaces around.
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim().to_ascii_lowercase();
        Self::BUILT_IN
            .into_iter()
            .chain([AppIcon::Custom])
            .find(|icon| icon.id() == value)
    }

    /// A stored value that is not an icon this build knows (one a newer
    /// build wrote) loads as Classic, without failing the rest of the file
    /// it sits in.
    pub fn deserialize_or_classic<'de, D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = serde_json::Value::deserialize(deserializer)?;
        Ok(value
            .as_str()
            .and_then(Self::parse)
            .unwrap_or(Self::Classic))
    }

    /// The shipped full-bleed artwork, 256 px PNG: the window and taskbar
    /// icon on Windows and Linux, and the picture on its Settings tile.
    /// `None` for Custom, whose picture is a file.
    pub fn png(self) -> Option<&'static [u8]> {
        match self {
            AppIcon::Classic => Some(include_bytes!(
                "../../assets/icons/hicolor/256x256/apps/quill.png"
            )),
            AppIcon::Midnight => Some(include_bytes!("../../assets/icons/app/midnight.png")),
            AppIcon::Sunset => Some(include_bytes!("../../assets/icons/app/sunset.png")),
            AppIcon::Mint => Some(include_bytes!("../../assets/icons/app/mint.png")),
            AppIcon::Violet => Some(include_bytes!("../../assets/icons/app/violet.png")),
            AppIcon::Custom => None,
        }
    }

    /// The shipped Dock artwork on the macOS icon grid (with its margin),
    /// 512 px PNG. `None` for Classic, which is the bundle's own icon, and
    /// for Custom.
    pub fn macos_png(self) -> Option<&'static [u8]> {
        match self {
            AppIcon::Midnight => Some(include_bytes!("../../assets/icons/app/midnight-macos.png")),
            AppIcon::Sunset => Some(include_bytes!("../../assets/icons/app/sunset-macos.png")),
            AppIcon::Mint => Some(include_bytes!("../../assets/icons/app/mint-macos.png")),
            AppIcon::Violet => Some(include_bytes!("../../assets/icons/app/violet-macos.png")),
            AppIcon::Classic | AppIcon::Custom => None,
        }
    }

    /// The asset path its Settings tile draws ([`asset`] serves it);
    /// `None` for Custom, whose tile draws its file.
    pub fn asset_path(self) -> Option<&'static str> {
        match self {
            AppIcon::Classic => Some("app-icons/classic.png"),
            AppIcon::Midnight => Some("app-icons/midnight.png"),
            AppIcon::Sunset => Some("app-icons/sunset.png"),
            AppIcon::Mint => Some("app-icons/mint.png"),
            AppIcon::Violet => Some("app-icons/violet.png"),
            AppIcon::Custom => None,
        }
    }
}

/// The bytes of an `app-icons/…` asset path, for the app's asset source.
pub fn asset(path: &str) -> Option<&'static [u8]> {
    AppIcon::BUILT_IN
        .into_iter()
        .find(|icon| icon.asset_path() == Some(path))
        .and_then(AppIcon::png)
}

/// The picture to show: a shipped icon, or the custom picture's PNG bytes
/// (square, [`custom::SIDE`] px).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Artwork {
    Shipped(AppIcon),
    Custom(Vec<u8>),
}

impl Artwork {
    /// What `icon` shows. Custom reads `custom_file`; a custom choice whose
    /// file is unset, gone, over [`MAX_STORED_BYTES`] or unreadable shows Classic.
    pub fn of(icon: AppIcon, custom_file: Option<&Path>) -> Artwork {
        use std::io::Read as _;
        if icon != AppIcon::Custom {
            return Artwork::Shipped(icon);
        }
        let Some(path) = custom_file else {
            return Artwork::Shipped(AppIcon::Classic);
        };
        let Ok(file) = std::fs::File::open(path) else {
            return Artwork::Shipped(AppIcon::Classic);
        };
        let mut png = Vec::new();
        if file
            .take(MAX_STORED_BYTES + 1)
            .read_to_end(&mut png)
            .is_err()
            || png.len() as u64 > MAX_STORED_BYTES
        {
            return Artwork::Shipped(AppIcon::Classic);
        }
        Artwork::Custom(png)
    }

    /// The name traces print.
    fn name(&self) -> &'static str {
        match self {
            Artwork::Shipped(icon) => icon.id(),
            Artwork::Custom(_) => AppIcon::Custom.id(),
        }
    }

    /// Whether this is the icon the app was built with.
    #[cfg_attr(not(feature = "ui"), allow(dead_code, reason = "UI builds only"))]
    fn is_built_in_icon(&self) -> bool {
        matches!(self, Artwork::Shipped(AppIcon::Classic))
    }

    /// The Dock's PNG: the shipped macOS artwork, or the custom picture
    /// as it is. `None` shows the bundle's icon.
    #[cfg_attr(
        not(all(target_os = "macos", feature = "ui")),
        allow(dead_code, reason = "the Dock only")
    )]
    fn macos_png(&self) -> Option<&[u8]> {
        match self {
            Artwork::Shipped(icon) => icon.macos_png(),
            Artwork::Custom(png) => Some(png),
        }
    }

    /// A straight RGBA picture at `side` × `side` pixels, for the
    /// platforms that take raw pixels.
    #[cfg(feature = "ui")]
    pub(crate) fn rgba(&self, side: u32) -> Option<image::RgbaImage> {
        let png = match self {
            Artwork::Shipped(icon) => icon.png()?,
            Artwork::Custom(png) => png.as_slice(),
        };
        let mut reader =
            image::ImageReader::with_format(std::io::Cursor::new(png), image::ImageFormat::Png);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(2048);
        limits.max_image_height = Some(2048);
        limits.max_alloc = Some(32 * 1024 * 1024);
        reader.limits(limits);
        let decoded = reader.decode().ok()?.into_rgba8();
        if decoded.width() == side && decoded.height() == side {
            return Some(decoded);
        }
        Some(image::imageops::resize(
            &decoded,
            side,
            side,
            image::imageops::FilterType::Lanczos3,
        ))
    }
}

/// `QUILL_TRACE_STATUS=1`: print icon changes (same switch as the badge).
fn trace(line: &str) {
    if std::env::var_os("QUILL_TRACE_STATUS").is_some() {
        eprintln!("{line}");
    }
}

/// The main window exists: remember what the platform needs to reach it.
/// Call [`apply`] after it; again for a window that replaces one lost with
/// the GPU.
#[cfg(feature = "ui")]
pub fn attach(window: &impl raw_window_handle::HasWindowHandle) {
    #[cfg(target_os = "linux")]
    x11::set_window(window);
    #[cfg(not(target_os = "linux"))]
    let _ = window;
}

/// Show `artwork` as the app's icon. Call on the UI thread. Classic gives
/// back the icon the app was built with.
pub fn apply(artwork: Artwork) {
    let name = artwork.name();
    #[cfg(all(windows, feature = "ui"))]
    let shown = win::apply(&artwork);
    #[cfg(all(target_os = "macos", feature = "ui"))]
    let shown = mac::apply(&artwork);
    #[cfg(all(target_os = "linux", feature = "ui"))]
    let shown = x11::apply(artwork);
    #[cfg(not(any(
        all(windows, feature = "ui"),
        all(target_os = "macos", feature = "ui"),
        all(target_os = "linux", feature = "ui")
    )))]
    let shown = {
        let _ = artwork;
        false
    };
    trace(&format!("app-icon: {name} shown={shown}"));
}

/// Show `artwork` as the tray's full-color icon (Windows and Linux; the
/// monochrome glyph and the macOS menu bar keep their own). Classic, or a
/// picture that does not decode, is Quill's logo.
#[cfg(feature = "ui")]
pub fn apply_tray(artwork: &Artwork) {
    let rgba = match artwork.is_built_in_icon() {
        true => None,
        false => artwork
            .rgba(crate::tray::ICON_SIZE)
            .map(image::RgbaImage::into_raw),
    };
    let taken = crate::tray::color_icon::set(rgba);
    // The tray redraws on its next tick; wake it now.
    crate::wake::CHROME.poke();
    trace(&format!("app-icon: tray {} taken={taken}", artwork.name()));
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
