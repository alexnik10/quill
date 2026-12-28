//! The filled icons a style file can ask for (`icon.set: filled`): Google's
//! Material Symbols (Rounded, filled, weight 400, 24 px) in place of Lucide.
//!
//! An icon's name becomes a drawing in the kit's `Icon`, which asks one hook
//! for the path to draw. [`path_for`] is the answer to it; [`load`] is what the
//! app's assets have under that path. The files are in
//! `assets/icons/material-symbols`, as Google publishes them.
#![deny(clippy::indexing_slicing)]

mod stays;
#[cfg(not(target_family = "wasm"))]
mod table;

pub use stays::{NOT_DRAWN, STAYS};
#[cfg(not(target_family = "wasm"))]
use table::TABLE;

/// The website's demo reads no style files and has none of them.
#[cfg(target_family = "wasm")]
const TABLE: &[Filled] = &[];

/// One icon in the filled set.
struct Filled {
    /// The name of today's icon.
    icon: &'static str,
    /// Where the app's assets have the filled one.
    path: &'static str,
    /// Google's file.
    file: &'static [u8],
    /// What of it is shown: left, top and side.
    square: [f32; 3],
}

fn find(path: &str, folder: &str) -> Option<&'static Filled> {
    let icon = path.strip_prefix(folder)?.strip_suffix(".svg")?;
    let at = TABLE
        .binary_search_by(|filled| filled.icon.cmp(icon))
        .ok()?;
    TABLE.get(at)
}

/// The filled icon to draw for today's at `path` (`icons/bell.svg`); `None`
/// for one that stays as it is.
pub fn path_for(path: &str) -> Option<&'static str> {
    find(path, "icons/").map(|filled| filled.path)
}

/// The drawing at a path [`path_for`] gave: Google's file, cut to its square.
pub fn load(path: &str) -> Option<Vec<u8>> {
    let filled = find(path, "icons/filled/")?;
    let file = std::str::from_utf8(filled.file).ok()?;
    let (_, drawing) = file.split_once('>')?;
    let [left, top, side] = filled.square;
    let head = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="{left} {top} {side} {side}">"#
    );
    Some((head + drawing).into_bytes())
}

/// The paths of all of them.
pub fn paths() -> impl Iterator<Item = &'static str> {
    TABLE.iter().map(|filled| filled.path)
}

#[cfg(test)]
mod tests;
