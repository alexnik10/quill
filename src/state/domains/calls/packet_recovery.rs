//! Explicit stage machine for TDLib's `callPacketRecoveryModel` (Opus 1.6 DRED).
use crate::ids::{FileId, RequestId};
use crate::telegram::envelope::ParsedFile;
use std::path::{Path, PathBuf};

/// Lifecycle of the Opus 1.6 DRED packet recovery model for the current account.
///
/// Every in-flight stage carries the key that ends it (`request` for the TDLib
/// RPC, `file_id` for the background `downloadFile`), and sign-out / account
/// switch resets the machine to [`PacketRecoveryModelState::Idle`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum PacketRecoveryModelState {
    /// Not requested yet (or reset after sign-out).
    #[default]
    Idle,
    /// `getCallPacketRecoveryModel` is in flight; matched by `request`.
    Fetching { request: RequestId },
    /// The model metadata arrived and TDLib is downloading `file_id` in the
    /// background; `updateFile` advances it to `Ready` or `Failed`.
    Downloading { version: i32, file_id: FileId },
    /// The model file is present on disk and ready to pass to tgcalls.
    Ready {
        version: i32,
        file_id: FileId,
        local_path: PathBuf,
    },
    /// Fetching or downloading failed for this session (no retry loop).
    Failed { reason: String },
}

impl PacketRecoveryModelState {
    pub fn is_idle(&self) -> bool {
        matches!(self, Self::Idle)
    }

    pub fn begin_fetch(&mut self, request: RequestId) {
        *self = Self::Fetching { request };
    }

    /// Apply a `callPacketRecoveryModel` answer if it matches the in-flight
    /// `Fetching` request. Returns `true` when matched and applied.
    pub fn apply_model(
        &mut self,
        extra: Option<RequestId>,
        version: i32,
        file: &ParsedFile,
    ) -> bool {
        let Self::Fetching { request } = *self else {
            return false;
        };
        if extra != Some(request) {
            return false;
        }
        *self = if let Some(path) = file.usable_path() {
            Self::Ready {
                version,
                file_id: file.id,
                local_path: PathBuf::from(path),
            }
        } else if file.local.can_be_downloaded() {
            Self::Downloading {
                version,
                file_id: file.id,
            }
        } else {
            Self::Failed {
                reason: "packet recovery model cannot be downloaded".to_string(),
            }
        };
        true
    }

    /// Apply an error for `getCallPacketRecoveryModel` if it matches the
    /// in-flight `Fetching` request. Returns `true` when matched.
    pub fn apply_error(&mut self, extra: Option<RequestId>, reason: String) -> bool {
        let Self::Fetching { request } = *self else {
            return false;
        };
        if extra != Some(request) {
            return false;
        }
        *self = Self::Failed {
            reason: if reason.is_empty() {
                "failed to fetch packet recovery model".to_string()
            } else {
                reason
            },
        };
        true
    }

    /// Advance `Downloading` when `updateFile` (or an upsert) reports progress
    /// or completion for the model's `file_id`.
    pub fn on_file_updated(&mut self, file: &ParsedFile, from_file_update: bool, is_paused: bool) {
        let Self::Downloading { version, file_id } = *self else {
            return;
        };
        if file.id != file_id {
            return;
        }
        if let Some(path) = file.usable_path() {
            *self = Self::Ready {
                version,
                file_id,
                local_path: PathBuf::from(path),
            };
        } else if from_file_update && file.local.is_idle_incomplete() && !is_paused {
            *self = Self::Failed {
                reason: "packet recovery model download did not complete".to_string(),
            };
        }
    }

    /// File id waiting on a background download, if in `Downloading`.
    pub fn downloading_file_id(&self) -> Option<FileId> {
        match *self {
            Self::Downloading { file_id, .. } => Some(file_id),
            _ => None,
        }
    }

    /// Local path of the downloaded model, when `Ready`.
    pub fn local_path(&self) -> Option<&Path> {
        match self {
            Self::Ready { local_path, .. } => Some(local_path.as_path()),
            _ => None,
        }
    }

    /// Reset to `Idle` on sign-out or account switch.
    pub fn reset(&mut self) {
        *self = Self::Idle;
    }
}
