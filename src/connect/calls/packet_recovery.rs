//! Connect driver: TDLib 1.8.72 `callPacketRecoveryModel` (Opus 1.6 DRED).
use super::*;
use crate::calls::engine::read_opus_dnn_weights;
use crate::telegram::requests::{
    CALL_PACKET_RECOVERY_MODEL_VERSION, get_call_packet_recovery_model,
};
use std::path::Path;

/// Low priority for background download of the Opus 1.6 DRED model file
/// (TDLib priorities range 1..=32; 1 never starves interactive media).
const PACKET_RECOVERY_DOWNLOAD_PRIORITY: i32 = 1;

impl<S: JsonSender> ConnectDriver<S> {
    /// Returns `true` when an available call engine is installed and reports
    /// Opus 1.6 DRED support.
    pub(crate) fn call_engine_supports_opus_dred(&self) -> bool {
        self.call_engine
            .as_ref()
            .is_some_and(|engine| engine.is_available() && engine.supports_opus_dred())
    }

    /// Requests `getCallPacketRecoveryModel(1)` once per authorized session
    /// when the loaded call engine supports Opus 1.6 DRED and the state
    /// machine is `Idle`. No-op when DRED is unsupported, unauthorized, or
    /// already fetched/in-flight/failed.
    pub fn maybe_fetch_call_packet_recovery_model(
        &mut self,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active()
            || !self.call_engine_supports_opus_dred()
            || !self.session.calls.packet_recovery_model.is_idle()
        {
            return Ok(None);
        }
        let extra = self
            .session
            .request(RequestPurpose::GetCallPacketRecoveryModel, None);
        if let Err(err) = self.sender.send_json(&get_call_packet_recovery_model(
            extra,
            CALL_PACKET_RECOVERY_MODEL_VERSION,
        )) {
            self.session.requests.take(extra);
            return Err(err);
        }
        self.session.calls.packet_recovery_model.begin_fetch(extra);
        Ok(Some(extra))
    }

    /// Advances the packet recovery model download when needed and keeps the
    /// engine's group-call weights path synced with session state.
    pub(crate) fn pump_call_packet_recovery_model(&mut self) -> Result<(), ConnectSendError> {
        let mut download_err = None;
        if self.chats_path_active()
            && self.call_engine_supports_opus_dred()
            && let Some(file_id) = self
                .session
                .calls
                .packet_recovery_model
                .downloading_file_id()
            && let Err(err) = self.download_file(file_id, PACKET_RECOVERY_DOWNLOAD_PRIORITY)
        {
            download_err = Some(err);
        }
        let ready_path = if self.call_engine_supports_opus_dred() {
            self.session
                .calls
                .packet_recovery_model
                .local_path()
                .map(Path::to_path_buf)
        } else {
            None
        };
        if let Some(engine) = self.call_engine.as_deref_mut() {
            engine.set_opus_dnn_weights_path(ready_path);
        }
        match download_err {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    /// Reads the downloaded Opus 1.6 DRED weights for a 1:1 call connect when
    /// DRED is supported and the model is `Ready`. Falls back to `None` on any
    /// I/O error, missing file, empty file, or oversized file.
    pub(crate) fn read_call_packet_recovery_weights(&self) -> Option<Vec<u8>> {
        if !self.call_engine_supports_opus_dred() {
            return None;
        }
        self.session
            .calls
            .packet_recovery_model
            .local_path()
            .and_then(read_opus_dnn_weights)
    }
}
