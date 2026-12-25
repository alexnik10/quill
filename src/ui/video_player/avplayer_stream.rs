//! `AVAssetResourceLoaderDelegate` for progressive streaming into macOS
//! `AVPlayer` from [`quill::video_stream::StreamBuffer`].
#![deny(clippy::indexing_slicing)]

use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{AllocAnyThread, DefinedClass, MainThreadMarker, Message, define_class, msg_send};
use objc2_av_foundation::{
    AVAssetResourceLoader, AVAssetResourceLoaderDelegate, AVAssetResourceLoadingRequest, AVURLAsset,
};
use objc2_foundation::{NSData, NSError, NSObject, NSObjectProtocol, NSString, NSURL};
use quill::locks::lock_or_recover;
use quill::video_stream::{StreamBuffer, StreamReadOutcome};
use std::sync::{Arc, Mutex};

const MAX_CHUNK_BYTES: usize = 256 * 1024;

struct LoaderState {
    stream: Arc<StreamBuffer>,
    pending: Vec<Retained<AVAssetResourceLoadingRequest>>,
}

// SAFETY: `LoaderState` is only accessed via `DispatchQueue::main()` (except
// `StreamBuffer` itself which is `Send + Sync`).
unsafe impl Send for LoaderState {}

impl LoaderState {
    fn fulfill_pending(&mut self) {
        let mut remaining = Vec::with_capacity(self.pending.len());
        for request in self.pending.drain(..) {
            if !fulfill_one(&self.stream, &request) {
                remaining.push(request);
            }
        }
        self.pending = remaining;
    }
}

fn uti_for_mime(mime: &str) -> &'static str {
    if mime.eq_ignore_ascii_case("video/quicktime") {
        "com.apple.quicktime-movie"
    } else if mime.eq_ignore_ascii_case("video/webm") {
        "org.webmproject.webm"
    } else {
        "public.mpeg-4"
    }
}

/// Returns `true` if `request` finished (or errored) and should be removed.
fn fulfill_one(stream: &StreamBuffer, request: &AVAssetResourceLoadingRequest) -> bool {
    // SAFETY: `request` is a valid AVAssetResourceLoadingRequest on the main queue.
    unsafe {
        if request.isCancelled() || request.isFinished() {
            return true;
        }
        if let Some(info) = request.contentInformationRequest() {
            let uti = NSString::from_str(uti_for_mime(stream.mime_type()));
            info.setContentType(Some(&uti));
            info.setContentLength(i64::try_from(stream.total_size()).unwrap_or(i64::MAX));
            info.setByteRangeAccessSupported(true);
        }
        let Some(data_req) = request.dataRequest() else {
            request.finishLoading();
            return true;
        };
        let total = stream.total_size();
        let req_offset = u64::try_from(data_req.requestedOffset()).unwrap_or(0);
        let req_len = u64::try_from(data_req.requestedLength()).unwrap_or(0);
        let end = if data_req.requestsAllDataToEndOfResource() {
            total
        } else {
            req_offset.saturating_add(req_len).min(total)
        };
        let mut cursor = u64::try_from(data_req.currentOffset()).unwrap_or(req_offset);
        while cursor < end {
            let want = usize::try_from(end.saturating_sub(cursor))
                .unwrap_or(MAX_CHUNK_BYTES)
                .min(MAX_CHUNK_BYTES);
            match stream.try_read(cursor, want) {
                StreamReadOutcome::Data(bytes) => {
                    let len = bytes.len() as u64;
                    let data = NSData::with_bytes(&bytes);
                    data_req.respondWithData(&data);
                    cursor = cursor.saturating_add(len);
                }
                StreamReadOutcome::Pending => return false,
                StreamReadOutcome::Eof => {
                    request.finishLoading();
                    return true;
                }
                StreamReadOutcome::Err(_) => {
                    let err = NSError::errorWithDomain_code_userInfo(
                        &NSString::from_str("QuillStreamError"),
                        -1,
                        None,
                    );
                    request.finishLoadingWithError(Some(&err));
                    return true;
                }
            }
        }
        request.finishLoading();
        true
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "QuillStreamResourceLoaderDelegate"]
    #[ivars = Arc<Mutex<LoaderState>>]
    struct ResourceLoaderDelegate;

    unsafe impl NSObjectProtocol for ResourceLoaderDelegate {}

    unsafe impl AVAssetResourceLoaderDelegate for ResourceLoaderDelegate {
        #[unsafe(method(resourceLoader:shouldWaitForLoadingOfRequestedResource:))]
        fn should_wait_for_loading(
            &self,
            _resource_loader: &AVAssetResourceLoader,
            loading_request: &AVAssetResourceLoadingRequest,
        ) -> bool {
            quill::thread_guard::ffi_boundary(false, || {
                let mut state = lock_or_recover(self.ivars());
                if !fulfill_one(&state.stream, loading_request) {
                    state.pending.push(loading_request.retain());
                }
                true
            })
        }

        #[unsafe(method(resourceLoader:didCancelLoadingRequest:))]
        fn did_cancel_loading(
            &self,
            _resource_loader: &AVAssetResourceLoader,
            loading_request: &AVAssetResourceLoadingRequest,
        ) {
            quill::thread_guard::ffi_boundary((), || {
                let mut state = lock_or_recover(self.ivars());
                state
                    .pending
                    .retain(|req| !std::ptr::eq(Retained::as_ptr(req), loading_request));
            });
        }
    }
);

/// What happens to the download when the loader goes.
enum StreamEnd {
    /// The player is done with the clip.
    Cancel,
    /// Another decoder reads it on.
    Leave,
}

pub(super) struct StreamResourceLoader {
    _delegate: Retained<ResourceLoaderDelegate>,
    state: Arc<Mutex<LoaderState>>,
    on_drop: StreamEnd,
}

struct WakeBox(Arc<Mutex<LoaderState>>);
// SAFETY: `LoaderState` is only accessed on `DispatchQueue::main()` inside
// `exec_async`, and `Mutex` protects cross-thread sharing.
unsafe impl Send for WakeBox {}

impl StreamResourceLoader {
    pub(super) fn attach(
        stream: Arc<StreamBuffer>,
        _mtm: MainThreadMarker,
    ) -> (Retained<AVURLAsset>, Self) {
        let ext = if stream.mime_type().eq_ignore_ascii_case("video/quicktime") {
            "mov"
        } else {
            "mp4"
        };
        let url_str = format!("quill-stream://file/{}.{ext}", stream.file_id().0);
        let url = NSURL::URLWithString(&NSString::from_str(&url_str))
            .unwrap_or_else(|| NSURL::fileURLWithPath(&NSString::from_str("/dev/null")));
        // SAFETY: `AVURLAsset::URLAssetWithURL_options` is safe on any thread.
        let asset = unsafe { AVURLAsset::URLAssetWithURL_options(&url, None) };

        let state = Arc::new(Mutex::new(LoaderState {
            stream: stream.clone(),
            pending: Vec::new(),
        }));
        let this = ResourceLoaderDelegate::alloc().set_ivars(state.clone());
        // SAFETY: NSObject designated initializer.
        let delegate: Retained<ResourceLoaderDelegate> = unsafe { msg_send![super(this), init] };

        let main_queue = DispatchQueue::main();
        // SAFETY: `delegate` implements `AVAssetResourceLoaderDelegate` and
        // `main_queue` outlives the asset.
        unsafe {
            asset
                .resourceLoader()
                .setDelegate_queue(Some(ProtocolObject::from_ref(&*delegate)), Some(main_queue));
        }

        let wake_state = Arc::downgrade(&state);
        stream.set_data_available_wake(Box::new(move || {
            let Some(strong) = wake_state.upgrade() else {
                return;
            };
            let boxed = WakeBox(strong);
            DispatchQueue::main().exec_async(move || {
                let mut guard = lock_or_recover(&boxed.0);
                guard.fulfill_pending();
            });
        }));

        (
            asset,
            Self {
                _delegate: delegate,
                state,
                on_drop: StreamEnd::Cancel,
            },
        )
    }
}

impl StreamResourceLoader {
    /// Go without ending the clip's download.
    pub(super) fn leave_stream(mut self) {
        self.on_drop = StreamEnd::Leave;
    }
}

impl Drop for StreamResourceLoader {
    fn drop(&mut self) {
        let mut state = lock_or_recover(&self.state);
        if matches!(self.on_drop, StreamEnd::Cancel) {
            state.stream.cancel();
            state.fulfill_pending();
        }
        state.pending.clear();
    }
}
