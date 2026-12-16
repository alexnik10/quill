//! The call-engine abstraction, the tgcalls engine (`libquill_calls`,
//! loaded at runtime) and the mock engine tests drive.
mod api;
mod conference;
mod external;
mod mock;
mod stream;
mod stream_feeder;
#[cfg(not(target_arch = "wasm32"))]
mod tgcalls;
#[cfg(target_arch = "wasm32")]
mod tgcalls {
    use super::*;

    pub struct TgcallsEngine;

    impl TgcallsEngine {
        pub fn load() -> Result<Self, EngineError> {
            Err(EngineError::Unavailable)
        }
    }

    pub fn await_call_teardown(_deadline: crate::clock::Instant) {}
    pub fn preload_tgcalls() {}
}
mod types;

pub use api::*;
pub use conference::*;
pub use external::*;
pub use mock::*;
pub use stream::*;
pub use stream_feeder::*;
pub use tgcalls::{TgcallsEngine, await_call_teardown, preload_tgcalls};
pub use types::*;

/// Group-call and stream frames go to live feeds as planes.
use crate::calls::live_video::{LiveFrame, LiveKey};

pub(crate) use types::{CallMediaConfig, CallbackShared, VideoSource, retained_call_media};
