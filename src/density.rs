//! Display density (Settings → Appearance → Compact mode). The sizes each
//! density draws with are the style's ([`crate::style::Shape`]).
#![deny(clippy::indexing_slicing)]

use serde::{Deserialize, Serialize};

/// How tightly the chat list and the conversation are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Density {
    #[default]
    Standard,
    Compact,
}
