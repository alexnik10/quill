//! Inspection and DRED configuration helpers for [`MockEngine`].
use super::*;

impl MockEngine {
    pub fn started_calls(&self) -> Vec<(i32, i64, bool)> {
        self.inner.lock_or_recover().started_calls.clone()
    }

    pub fn accepted_calls(&self) -> Vec<i32> {
        self.inner.lock_or_recover().accepted_calls.clone()
    }

    pub fn signaling_received(&self) -> Vec<(i32, Vec<u8>)> {
        self.inner.lock_or_recover().signaling_received.clone()
    }

    pub fn hung_up_calls(&self) -> Vec<i32> {
        self.inner.lock_or_recover().hung_up_calls.clone()
    }

    pub fn mute_changes(&self) -> Vec<(i32, bool)> {
        self.inner.lock_or_recover().mute_changes.clone()
    }

    pub fn set_supports_opus_dred(&self, supported: bool) {
        self.inner.lock_or_recover().supports_opus_dred = supported;
    }

    pub fn opus_dnn_weights_path(&self) -> Option<std::path::PathBuf> {
        self.inner.lock_or_recover().opus_dnn_weights_path.clone()
    }
}
