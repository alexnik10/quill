//! Connection indicator: how the TDLib connection state renders.
use super::*;
use crate::lang::{keys, tr};

/// Slice parity:platform-offline-indicator — what the UI renders for a
/// TDLib connection state. Only `Ready` is "connected" (no indicator);
/// every other state renders the offline/connection indicator.
/// `Unknown` is treated as transitional (falls back to "Connecting…"),
/// never as connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionIndicator {
    /// Fully offline — the "Waiting for network…" label.
    Offline,
    /// Connecting / updating / proxy — spinner plus the per-state
    /// label ("Connecting…", "Updating…", "Connecting to proxy…").
    /// (Slice parity:platform-reconnect-states.)
    Transitioning(&'static str),
}

impl ConnectionIndicator {
    /// The label the connection pill renders for this indicator.
    pub fn label(&self) -> &'static str {
        match self {
            ConnectionIndicator::Offline => tr(keys::Q_MISC_CONNECTION_WAITING),
            ConnectionIndicator::Transitioning(label) => label,
        }
    }
}

/// Slice parity:platform-offline-indicator — `Session::connection` →
/// indicator visibility. `None` = `Ready` = connected, nothing renders.
pub fn connection_indicator(state: ConnectionState) -> Option<ConnectionIndicator> {
    match state {
        ConnectionState::Ready | ConnectionState::Initial => None,
        ConnectionState::WaitingForNetwork => Some(ConnectionIndicator::Offline),
        ConnectionState::ConnectingToProxy => Some(ConnectionIndicator::Transitioning(tr(
            keys::Q_MISC_CONNECTION_PROXY,
        ))),
        ConnectionState::Connecting => Some(ConnectionIndicator::Transitioning(tr(
            keys::Q_MISC_CONNECTION_CONNECTING,
        ))),
        ConnectionState::Updating => Some(ConnectionIndicator::Transitioning(tr(
            keys::Q_MISC_CONNECTION_UPDATING,
        ))),
        ConnectionState::Unknown => Some(ConnectionIndicator::Transitioning(tr(
            keys::Q_MISC_CONNECTION_CONNECTING,
        ))),
    }
}

impl Session {
    /// Slice parity:platform-offline-errors — whether the client is
    /// currently offline for send/call purposes. `Ready` and `Updating`
    /// are online (`Updating` is live sync; sends/calls still work —
    /// see #218 mapping it to Transitioning). `Initial` has not heard from
    /// TDLib yet and shows no offline strip, so it is not offline either.
    /// Other connection states mean TDLib has no usable live connection.
    pub fn is_offline(&self) -> bool {
        match self.connection {
            ConnectionState::Ready | ConnectionState::Updating | ConnectionState::Initial => false,
            ConnectionState::WaitingForNetwork
            | ConnectionState::ConnectingToProxy
            | ConnectionState::Connecting
            | ConnectionState::Unknown => true,
        }
    }
}
