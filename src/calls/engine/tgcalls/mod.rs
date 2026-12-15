//! `TgcallsEngine`: 1:1 and group calls on Telegram Desktop's own call
//! library, tgcalls, loaded at runtime as `libquill_calls`
//! (docs/decisions/tgcalls-engine.md), and live streams in broadcast
//! mode, whose time and part requests the driver answers.
//!
//! The library has no audio devices, as Telegram Desktop builds it: Quill's
//! microphone capture pushes 10 ms frames in (the external frame sender),
//! and the call's sound comes out to a `StreamPlayer`.
use super::*;
use quill_calls_sys::{Loader, qc_p2p, qc_video_capture};
use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::ptr::NonNull;
use std::sync::{Arc, OnceLock};

mod call_engine;
mod callbacks;
mod config;
mod devices;
mod group;
mod group_callbacks;
mod group_conference;
mod group_config;
mod reaper;
mod sender;
mod sound;

pub use reaper::await_call_teardown;

use callbacks::CallContext;
use reaper::Reaper;
use sound::SoundSlot;

/// The library, loaded once and never unloaded (tgcalls keeps its threads).
static LIBRARY: OnceLock<Result<Loader, String>> = OnceLock::new();

fn library() -> Result<&'static Loader, EngineError> {
    LIBRARY
        .get_or_init(|| {
            Loader::load_default_after(crate::first_load::settle).map_err(|err| err.to_string())
        })
        .as_ref()
        .map_err(|err| {
            crate::advanced::debug_mode::call_log(&format!("[call] tgcalls: {err}"));
            EngineError::Unavailable
        })
}

/// `value` as a C string; a NUL inside fails `op`.
fn text(op: &'static str, value: &str) -> Result<CString, EngineError> {
    CString::new(value).map_err(|_| EngineError::Engine { op, code: -1 })
}

/// Load the library off the UI thread, ahead of the first engine.
pub fn preload_tgcalls() {
    let _ = library();
}

struct Native<T>(NonNull<T>);

// SAFETY: quill_calls.h lets every function be called from any thread, and
// the destroy functions from anywhere but their own callbacks.
unsafe impl<T> Send for Native<T> {}

impl<T> Clone for Native<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Native<T> {}

impl<T> Native<T> {
    fn new(pointer: *mut T) -> Option<Self> {
        NonNull::new(pointer).map(Self)
    }

    fn as_ptr(self) -> *mut T {
        self.0.as_ptr()
    }
}

/// Whether a 1:1 call has its tgcalls instance. A call that is hung up is
/// gone from the engine's table, so there is no ended stage here.
enum P2pStage {
    /// Before `connect`, or after a retry retired the instance: TDLib
    /// signaling that arrived meanwhile waits here, in order.
    Unconnected {
        pending_signaling: Vec<Vec<u8>>,
    },
    Live {
        handle: Native<qc_p2p>,
    },
}

/// One 1:1 call, by TDLib call id.
struct P2pCall {
    context: Arc<CallContext>,
    stage: P2pStage,
    /// Feeder threads' way in; cleared before the handle goes away.
    gate: Arc<sender::Gate>,
    media: CallMediaConfig,
    muted: bool,
    camera: Option<Native<qc_video_capture>>,
    /// The external source a screen share pushes into, owned by Quill: the
    /// gate borrows it, so it's freed only after the gate lets go.
    screen: Option<Native<qc_video_capture>>,
}

pub struct TgcallsEngine {
    api: &'static Loader,
    protocol: EngineProtocol,
    calls: HashMap<i32, P2pCall>,
    /// Group calls, by TDLib group call id.
    groups: HashMap<i32, group::GroupCall>,
    /// Instances still being made, off this thread.
    offers: group::GroupOffers,
    /// The media viewer's volume, for the streams Quill plays.
    stream_volume: f32,
    callback: Arc<CallbackShared>,
    /// Where this engine's calls end.
    reaper: Arc<Reaper>,
    /// Local path of the downloaded Opus 1.6 DRED model for group calls.
    opus_dnn_weights_path: Option<std::path::PathBuf>,
}

impl TgcallsEngine {
    pub fn load() -> Result<Self, EngineError> {
        Self::load_with(reaper::shared())
    }

    /// Returns `true` when the loaded `libquill_calls` supports Opus 1.6 DRED.
    pub fn supports_opus_dred(&self) -> bool {
        self.api.supports_opus_dred()
    }

    fn load_with(reaper: Arc<Reaper>) -> Result<Self, EngineError> {
        let api = library()?;
        // SAFETY: the library returns a NUL-ended string it keeps for the
        // life of the process.
        let versions = unsafe { CStr::from_ptr((api.qc_library_versions)()) }
            .to_string_lossy()
            .lines()
            .map(str::to_owned)
            .collect();
        // SAFETY: no arguments; reads a constant.
        let max_layer = unsafe { (api.qc_max_layer)() };
        Ok(Self {
            api,
            protocol: EngineProtocol {
                udp_p2p: true,
                udp_reflector: true,
                // tdesktop's kMinLayer (calls_instance.cpp).
                min_layer: 65,
                max_layer,
                library_versions: versions,
            },
            calls: HashMap::new(),
            groups: HashMap::new(),
            offers: group::GroupOffers::default(),
            stream_volume: 1.0,
            callback: Arc::new(CallbackShared::new()),
            reaper,
            opus_dnn_weights_path: None,
        })
    }

    fn call(&self, call_id: i32) -> Result<&P2pCall, EngineError> {
        self.calls
            .get(&call_id)
            .ok_or(EngineError::NoSuchCall(call_id))
    }

    fn call_mut(&mut self, call_id: i32) -> Result<&mut P2pCall, EngineError> {
        self.calls
            .get_mut(&call_id)
            .ok_or(EngineError::NoSuchCall(call_id))
    }

    /// Opens (or reopens, for another speaker) the output the call's sound
    /// plays on, off this thread.
    fn open_sound(&mut self, call_id: i32) -> Result<(), EngineError> {
        let hold = self.reaper.hold();
        let call = self.call_mut(call_id)?;
        let name = devices::speaker_name(call.media.speaker.as_deref());
        call.context
            .sound
            .open(call_id.to_string(), name, 1.0, false, hold);
        Ok(())
    }

    /// Sends `camera` (a device id) or stops sending video for `None`.
    fn apply_camera(&mut self, call_id: i32) -> Result<(), EngineError> {
        let api = self.api;
        let call = self.call_mut(call_id)?;
        let wanted = call.media.video.camera().map(str::to_owned);
        match (wanted, call.camera) {
            (Some(device), Some(capture)) => {
                let device = text("qc_video_capture_switch_camera", &device)?;
                // SAFETY: `capture` is Quill's live reference.
                unsafe { (api.qc_video_capture_switch_camera)(capture.as_ptr(), device.as_ptr()) };
            }
            (Some(device), None) => {
                let device = text("qc_video_capture_camera", &device)?;
                // SAFETY: a NUL-ended id; the library returns a new source.
                let capture = unsafe { (api.qc_video_capture_camera)(device.as_ptr()) };
                let capture = Native::new(capture).ok_or(EngineError::NoCamera)?;
                // SAFETY: the context outlives the preview: it is cleared
                // before the capture is freed (`stop_camera`).
                unsafe {
                    (api.qc_video_capture_set_preview)(
                        capture.as_ptr(),
                        Some(callbacks::on_local_video),
                        call.context.as_user(),
                    );
                }
                call.camera = Some(capture);
            }
            (None, Some(_)) => {
                stop_camera(api, call);
                return Ok(());
            }
            (None, None) => return Ok(()),
        }
        if let (Some(handle), Some(capture)) = (call.handle(), call.camera) {
            // SAFETY: both are live; the call takes its own reference.
            unsafe { (api.qc_p2p_set_video_capture)(handle.as_ptr(), capture.as_ptr()) };
        }
        Ok(())
    }
}

/// Stops sending the camera and frees Quill's reference, as turning the
/// camera off does, so the next call can open the device without waiting
/// for this one's destroy behind the reaper's backlog.
fn stop_camera(api: &Loader, call: &mut P2pCall) {
    if let (Some(handle), Some(_)) = (call.handle(), call.camera) {
        // SAFETY: a live call; NULL stops sending video.
        unsafe { (api.qc_p2p_set_video_capture)(handle.as_ptr(), std::ptr::null_mut()) };
    }
    if let Some(capture) = call.camera.take() {
        // SAFETY: Quill's live reference; once the preview is cleared no
        // picture reaches the context, then the reference goes.
        unsafe {
            (api.qc_video_capture_set_preview)(capture.as_ptr(), None, std::ptr::null_mut());
            (api.qc_video_capture_free)(capture.as_ptr());
        }
    }
}

/// Stops screen pictures and drops Quill's reference to the share's source.
/// The call must no longer send it (another source, NULL, or destroyed).
fn release_screen(api: &Loader, call: &mut P2pCall) {
    call.gate.set_screen(None);
    if let Some(screen) = call.screen.take() {
        // SAFETY: Quill's live reference; the gate no longer borrows it.
        unsafe { (api.qc_video_capture_free)(screen.as_ptr()) };
    }
}

impl P2pCall {
    /// The instance, once `connect` made it.
    fn handle(&self) -> Option<Native<qc_p2p>> {
        match self.stage {
            P2pStage::Live { handle } => Some(handle),
            P2pStage::Unconnected { .. } => None,
        }
    }

    fn retire_instance(&mut self, api: &'static Loader, reaper: &Reaper) {
        let Some(handle) = self.handle() else {
            return;
        };
        self.stage = P2pStage::Unconnected {
            pending_signaling: Vec::new(),
        };
        let fresh = CallContext::new(self.context.call_id, &self.context.shared);
        let old = std::mem::replace(&mut self.context, Arc::new(fresh));
        old.retire();
        self.gate.close();
        old.sound.clear();
        if let Some(camera) = self.camera {
            // SAFETY: Quill's live reference; the new context stays in the
            // call until the preview is cleared (`stop_camera`).
            unsafe {
                (api.qc_video_capture_set_preview)(
                    camera.as_ptr(),
                    Some(callbacks::on_local_video),
                    self.context.as_user(),
                );
            }
        }
        reaper.hand_off(move || {
            // SAFETY: a live call destroyed once, never from its own
            // callback; its context outlives the destroy.
            unsafe { (api.qc_p2p_destroy)(handle.as_ptr()) };
            drop(old);
        });
    }
}

fn retire(api: &'static Loader, reaper: &Reaper, mut call: P2pCall) {
    call.context.retire();
    call.gate.close();
    call.context.sound.clear();
    stop_camera(api, &mut call);
    reaper.hand_off(move || destroy(api, &mut call));
}

fn destroy(api: &Loader, call: &mut P2pCall) {
    if let Some(handle) = call.handle() {
        call.stage = P2pStage::Unconnected {
            pending_signaling: Vec::new(),
        };
        crate::advanced::debug_mode::call_log(&format!(
            "[call] {} tgcalls end: {}",
            call.context.call_id,
            debug_info(api, handle)
        ));
        // SAFETY: a live call destroyed once, never from its own callback
        // (this runs on the reaper).
        unsafe { (api.qc_p2p_destroy)(handle.as_ptr()) };
    }
    release_screen(api, call);
}

impl Drop for TgcallsEngine {
    fn drop(&mut self) {
        for (_, call) in self.calls.drain() {
            retire(self.api, &self.reaper, call);
        }
        for (_, call) in self.groups.drain() {
            group::retire_group(self.api, &self.reaper, call);
        }
    }
}

/// The library's debug line for a call, for the call log.
fn debug_info(api: &Loader, handle: Native<qc_p2p>) -> String {
    // SAFETY: a live call; the string is the caller's to free.
    let raw = unsafe { (api.qc_p2p_debug_info)(handle.as_ptr()) };
    take_string(api, raw).unwrap_or_default()
}

/// Copies and frees a string the library allocated for the caller;
/// `None` for NULL.
fn take_string(api: &Loader, raw: *mut std::ffi::c_char) -> Option<String> {
    if raw.is_null() {
        return None;
    }
    // SAFETY: non-null and NUL-ended, freed once below.
    let text = unsafe { CStr::from_ptr(raw) }
        .to_string_lossy()
        .into_owned();
    // SAFETY: allocated by the library for the caller.
    unsafe { (api.qc_string_free)(raw) };
    Some(text)
}

fn new_call(call_id: i32, shared: &Arc<CallbackShared>) -> P2pCall {
    P2pCall {
        context: Arc::new(CallContext::new(call_id, shared)),
        stage: P2pStage::Unconnected {
            pending_signaling: Vec::new(),
        },
        gate: Arc::new(sender::Gate::default()),
        media: CallMediaConfig {
            mic: None,
            speaker: None,
            video: VideoSource::Off,
        },
        muted: false,
        camera: None,
        screen: None,
    }
}

/// The engine against the real library, when it's built: a call is made,
/// fed and ended without waiting on the network or a clock.
#[cfg(test)]
mod tests {
    use super::*;

    /// The engine for one test, with a reaper of its own, so a test waits
    /// behind no other test's teardown. Dropping it waits for the teardowns
    /// it handed off: the test binary must not exit while one runs.
    pub(super) struct TestEngine(Option<TgcallsEngine>, Arc<Reaper>);

    impl std::ops::Deref for TestEngine {
        type Target = TgcallsEngine;

        fn deref(&self) -> &TgcallsEngine {
            self.0.as_ref().expect("the engine lives until drop")
        }
    }

    impl std::ops::DerefMut for TestEngine {
        fn deref_mut(&mut self) -> &mut TgcallsEngine {
            self.0.as_mut().expect("the engine lives until drop")
        }
    }

    impl Drop for TestEngine {
        fn drop(&mut self) {
            if self.0.take().is_some() {
                self.1.wait_drained();
            }
        }
    }

    pub(super) fn engine() -> Option<TestEngine> {
        let reaper = Arc::new(Reaper::start());
        match TgcallsEngine::load_with(Arc::clone(&reaper)) {
            Ok(engine) => Some(TestEngine(Some(engine), reaper)),
            Err(_) => {
                eprintln!("SKIP: libquill_calls not built; run scripts/build-tgcalls.sh");
                None
            }
        }
    }

    fn params(engine: &TgcallsEngine) -> ConnectParams {
        ConnectParams {
            encryption_key: vec![42; 256],
            custom_parameters: String::new(),
            is_outgoing: true,
            servers: Vec::new(),
            library_versions: vec![engine.protocol.library_versions[0].clone()],
            p2p_allowed: true,
            mic_input: None,
            speaker_input: None,
            camera_input: None,
            opus_dnn_weights: None,
        }
    }

    #[test]
    fn the_protocol_offers_tdesktops_versions() {
        let Some(engine) = engine() else { return };
        let protocol = engine.protocol();
        assert!(protocol.udp_p2p && protocol.udp_reflector);
        assert!(protocol.max_layer >= 92);
        assert!(engine.supports_opus_dred());
        for version in ["7.0.0", "11.0.0"] {
            assert!(
                protocol.library_versions.iter().any(|v| v == version),
                "{:?} lacks {version}",
                protocol.library_versions
            );
        }
    }

    #[test]
    fn p2p_call_accepts_empty_and_non_empty_opus_dnn_weights() {
        let Some(mut engine) = engine() else { return };
        for (call_id, weights) in [
            (20, None),
            (21, Some(Vec::new())),
            (22, Some(vec![0xDE, 0xAD, 0xBE, 0xEF, 0x01, 0x02])),
        ] {
            let mut params = params(&engine);
            params.opus_dnn_weights = weights;
            engine.start_call(call_id, 77, true).unwrap();
            engine.connect(call_id, &params).unwrap();
            engine.hangup(call_id).unwrap();
        }
    }

    #[test]
    fn a_call_is_made_fed_and_ended() {
        let Some(mut engine) = engine() else { return };
        let params = params(&engine);
        engine.start_call(1, 77, true).unwrap();
        // Signaling before connect waits for the call.
        engine.send_signaling_data(1, &[1, 2, 3]).unwrap();
        assert!(
            engine
                .external_frame_sender(CaptureTarget::Private(1))
                .is_none()
        );

        engine.connect(1, &params).unwrap();
        assert!(engine.calls[&1].handle().is_some(), "the signaling went in");
        engine.set_muted(1, true).unwrap();
        let sender = engine
            .external_frame_sender(CaptureTarget::Private(1))
            .unwrap();
        let frame = vec![0u8; EXTERNAL_AUDIO_FRAME_BYTES];
        sender
            .send(
                ExternalDevice::Microphone,
                &frame,
                ExternalFrameMeta::default(),
            )
            .unwrap();

        // A retry replaces the instance.
        engine.connect(1, &params).unwrap();

        engine.hangup(1).unwrap();
        assert_eq!(
            sender.send(
                ExternalDevice::Microphone,
                &frame,
                ExternalFrameMeta::default()
            ),
            Err(EngineError::Unavailable)
        );
        assert!(engine.hangup(1).is_ok());
        assert_eq!(engine.set_muted(1, false), Err(EngineError::NoSuchCall(1)));
    }

    /// A callback stuck inside tgcalls holds `qc_p2p_destroy` until it
    /// returns, which is what a wedged teardown looks like from here.
    #[test]
    fn hanging_up_does_not_wait_for_the_library() {
        let Some(mut engine) = engine() else { return };
        let params = params(&engine);
        let (entered, in_callback) = std::sync::mpsc::channel::<()>();
        let (release, held) = std::sync::mpsc::channel::<()>();
        let held = std::sync::Mutex::new(held);
        engine.set_signaling_emitted_callback(Arc::new(move |_, _| {
            let _ = entered.send(());
            let _ = held.lock().unwrap().recv();
        }));
        engine.start_call(9, 77, true).unwrap();
        engine.connect(9, &params).unwrap();
        let sender = engine
            .external_frame_sender(CaptureTarget::Private(9))
            .unwrap();
        in_callback.recv().unwrap();

        engine.hangup(9).unwrap();

        let frame = vec![0u8; EXTERNAL_AUDIO_FRAME_BYTES];
        assert_eq!(
            sender.send(
                ExternalDevice::Microphone,
                &frame,
                ExternalFrameMeta::default()
            ),
            Err(EngineError::Unavailable)
        );
        assert_eq!(engine.set_muted(9, false), Err(EngineError::NoSuchCall(9)));
        drop(release);
    }

    #[test]
    fn a_call_without_an_agreed_version_is_refused() {
        let Some(mut engine) = engine() else { return };
        let mut params = params(&engine);
        params.library_versions.clear();
        engine.start_call(2, 77, false).unwrap();
        assert!(engine.connect(2, &params).is_err());
        assert!(
            engine
                .external_frame_sender(CaptureTarget::Private(2))
                .is_none()
        );
    }

    #[test]
    fn screen_share_swaps_the_video_source() {
        let Some(mut engine) = engine() else { return };
        let params = params(&engine);
        engine.start_call(3, 77, true).unwrap();
        engine.connect(3, &params).unwrap();
        engine.set_screen_share_enabled(3, true).unwrap();
        let sender = engine
            .external_frame_sender(CaptureTarget::Private(3))
            .unwrap();
        let meta = ExternalFrameMeta {
            timestamp_ms: 0,
            width: 64,
            height: 48,
        };
        let picture = vec![128u8; 64 * 48 * 3 / 2];
        sender.send(ExternalDevice::Screen, &picture, meta).unwrap();
        // Enabling again keeps the same source going.
        engine.set_screen_share_enabled(3, true).unwrap();
        sender.send(ExternalDevice::Screen, &picture, meta).unwrap();
        engine.set_screen_share_enabled(3, false).unwrap();
        assert_eq!(
            sender.send(ExternalDevice::Screen, &picture, meta),
            Err(EngineError::Unavailable)
        );
        engine.hangup(3).unwrap();
    }

    #[test]
    fn a_share_started_before_connect_survives_a_retry() {
        let Some(mut engine) = engine() else { return };
        let params = params(&engine);
        engine.start_call(4, 77, true).unwrap();
        engine.set_screen_share_enabled(4, true).unwrap();
        let meta = ExternalFrameMeta {
            timestamp_ms: 0,
            width: 64,
            height: 48,
        };
        let picture = vec![128u8; 64 * 48 * 3 / 2];
        for _ in 0..2 {
            engine.connect(4, &params).unwrap();
            assert!(engine.calls[&4].media.video.screen());
            let sender = engine
                .external_frame_sender(CaptureTarget::Private(4))
                .unwrap();
            sender.send(ExternalDevice::Screen, &picture, meta).unwrap();
        }
        engine.hangup(4).unwrap();
    }
}
