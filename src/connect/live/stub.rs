//! A `LiveConnect` with no TDLib behind it, for UI tests of the code that
//! runs only with a live client. Requests are kept, not sent
//! (`TdJson::recorded`); the test ingests the answers itself.
use super::*;
use crate::telegram::client::OwnedEnvelope;

impl LiveConnect {
    /// `None` when the stub library handle or the receive thread cannot
    /// be made.
    pub fn stub(
        credentials: TelegramCredentials,
        prepared: PreparedConnect,
        diagnostics: Arc<dyn DiagnosticSink>,
    ) -> Option<(LiveConnect, std::sync::mpsc::Sender<OwnedEnvelope>)> {
        let api = Arc::new(crate::telegram::ffi::TdJson::recording()?);
        let client_id = api.create_client_id();
        let sender = LiveSender::recording(api, client_id);
        let session = Session::new(AccountKey::primary(), diagnostics.clone());
        let driver = ConnectDriver::new(session, sender, credentials, prepared);
        let (answers, bridge) = ReceiveBridge::manual();
        let live = LiveConnect {
            driver,
            bridge,
            started: Instant::now(),
            _live: None,
        };
        Some((live, answers))
    }
}

impl LiveConnect {
    /// What a stub client has sent, in order.
    pub fn stub_sent(&self) -> Vec<String> {
        crate::telegram::ffi::TdJson::recorded(self.driver.sender_client_id())
    }
}

impl ConnectDriver<LiveSender> {
    fn sender_client_id(&self) -> i32 {
        self.sender.client_id()
    }
}
