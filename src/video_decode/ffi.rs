//! The runtime-loaded `quillvideo` shim (`native/quillvideo`): FFmpeg
//! behind a six-function C ABI. Loaded like tdjson, from the
//! package (next to the binary or in its `lib/`), `QUILL_VIDEO_LIB`, or a
//! development build under `vendor/ffmpeg/prefix`.

use std::ffi::{c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use super::nv12::{
    BufferPool, PixelOutput, Pixels, YuvColor, YuvMatrix, nv12_len, pack_nv12, plane_span,
};
use super::{AudioChunk, BgraPool, Demuxer, Item, MediaInfo, OpenOptions, VideoFrame, rotate_bgra};
use crate::video_stream::{LocalStreamRead, StreamBuffer};

/// `QV_ABI_VERSION` in `quillvideo.h`.
const ABI_VERSION: i32 = 5;
const QV_SEEK_SIZE: i32 = 0x10000;
const QV_SEEK_FORCE: i32 = 0x20000;
const QV_STREAM_EOF: i32 = -1;
const QV_STREAM_ERR: i32 = -2;
/// Ends the reason a shim of another ABI was passed over.
pub(super) const STALE_HINT: &str = "rebuild it with scripts/build-ffmpeg.sh";
const ITEM_VIDEO: i32 = 1;
const ITEM_AUDIO: i32 = 2;
/// `QV_PIXEL_*` in `quillvideo.h`.
const PIXEL_BGRA: i32 = 0;
const PIXEL_NV12: i32 = 1;
/// `QV_HW_*` in `quillvideo.h`.
const HW_OFF: i32 = 0;
const HW_ALLOWED: i32 = 1;
#[cfg(test)]
const HW_FAIL_THIRD_PICTURE: i32 = 2;
#[cfg(test)]
const HW_FAIL_THIRD_PICTURE_AND_REOPEN: i32 = 3;
#[cfg(test)]
const HW_FAIL_AT_END: i32 = 4;

/// The shim's stand-in hardware decoders (`QV_HW_FAIL_*`).
#[cfg(test)]
pub(super) enum StandIn {
    FailThirdPicture,
    FailThirdPictureAndReopen,
    DrainFails,
}

#[repr(C)]
struct QvOptions {
    max_width: i32,
    max_height: i32,
    threads: i32,
    want_audio: i32,
    hw: i32,
}

#[repr(C)]
struct QvInfo {
    duration: f64,
    frame_rate: f64,
    width: i32,
    height: i32,
    rotation: i32,
    has_video: i32,
    has_audio: i32,
    sample_rate: i32,
    channels: i32,
    video_codec: [u8; 24],
    audio_codec: [u8; 24],
    hw: i32,
}

impl QvInfo {
    fn empty() -> Self {
        Self {
            duration: 0.0,
            frame_rate: 0.0,
            width: 0,
            height: 0,
            rotation: 0,
            has_video: 0,
            has_audio: 0,
            sample_rate: 0,
            channels: 0,
            video_codec: [0; 24],
            audio_codec: [0; 24],
            hw: 0,
        }
    }
}

#[repr(C)]
struct QvItem {
    kind: i32,
    pts: f64,
    data: *const u8,
    stride: i32,
    width: i32,
    height: i32,
    samples: i32,
    format: i32,
    chroma: *const u8,
    chroma_stride: i32,
    matrix: i32,
    full_range: i32,
    convert_us: i32,
}

impl QvItem {
    fn empty() -> Self {
        Self {
            kind: 0,
            pts: 0.0,
            data: std::ptr::null(),
            stride: 0,
            width: 0,
            height: 0,
            samples: 0,
            format: PIXEL_BGRA,
            chroma: std::ptr::null(),
            chroma_stride: 0,
            matrix: 0,
            full_range: 0,
            convert_us: 0,
        }
    }
}

/// The shim's code for a layout.
fn pixel_code(output: PixelOutput) -> i32 {
    match output {
        PixelOutput::Bgra => PIXEL_BGRA,
        PixelOutput::Nv12 => PIXEL_NV12,
    }
}

/// A picture item's planes, checked: sides, strides and pointers, and the
/// bytes each plane spans (what the shim promises stays valid until the
/// next call). Pure, so the rules are tested without the shim.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum PictureLayout {
    Bgra {
        width: u32,
        height: u32,
        stride: usize,
        len: usize,
    },
    Nv12 {
        width: u32,
        height: u32,
        stride: usize,
        len: usize,
        chroma_stride: usize,
        chroma_len: usize,
    },
}

/// Check a picture item's layout fields; `Err` for anything a plane read
/// could go wrong on (non-positive or odd sides, strides narrower than a
/// row, null planes, an unknown layout, sizes that overflow).
pub(super) fn picture_layout(
    format: i32,
    (width, height): (i32, i32),
    (stride, chroma_stride): (i32, i32),
    (data_null, chroma_null): (bool, bool),
) -> Result<PictureLayout, &'static str> {
    let malformed = "decoder returned a malformed picture";
    let side = |v: i32| u32::try_from(v).ok().filter(|v| *v > 0);
    let (Some(w), Some(h)) = (side(width), side(height)) else {
        return Err(malformed);
    };
    let stride = usize::try_from(stride).map_err(|_| malformed)?;
    if data_null {
        return Err(malformed);
    }
    match format {
        PIXEL_BGRA => {
            let row = (w as usize).checked_mul(4).ok_or(malformed)?;
            let len = plane_span(stride, h as usize, row).ok_or(malformed)?;
            Ok(PictureLayout::Bgra {
                width: w,
                height: h,
                stride,
                len,
            })
        }
        PIXEL_NV12 => {
            if !w.is_multiple_of(2) || !h.is_multiple_of(2) || chroma_null {
                return Err(malformed);
            }
            let chroma_stride = usize::try_from(chroma_stride).map_err(|_| malformed)?;
            let len = plane_span(stride, h as usize, w as usize).ok_or(malformed)?;
            // `width / 2` pairs of two bytes: `width` bytes a row.
            let chroma_len =
                plane_span(chroma_stride, h as usize / 2, w as usize).ok_or(malformed)?;
            Ok(PictureLayout::Nv12 {
                width: w,
                height: h,
                stride,
                len,
                chroma_stride,
                chroma_len,
            })
        }
        _ => Err("decoder returned an unknown picture layout"),
    }
}

type QvStreamReadFn = unsafe extern "C" fn(*mut c_void, *mut u8, i32) -> i32;
type QvStreamSeekFn = unsafe extern "C" fn(*mut c_void, i64, i32) -> i64;
type OpenFn =
    unsafe extern "C" fn(*const c_char, *const QvOptions, *mut c_char, i32) -> *mut c_void;
type OpenStreamFn = unsafe extern "C" fn(
    *mut c_void,
    QvStreamReadFn,
    QvStreamSeekFn,
    *const QvOptions,
    *mut c_char,
    i32,
) -> *mut c_void;
type InfoFn = unsafe extern "C" fn(*mut c_void, *mut QvInfo);
type NextFn = unsafe extern "C" fn(*mut c_void, *mut QvItem) -> i32;
type SeekFn = unsafe extern "C" fn(*mut c_void, f64) -> i32;
type CloseFn = unsafe extern "C" fn(*mut c_void);
type SetOutputFn = unsafe extern "C" fn(*mut c_void, i32) -> i32;
type SetHdrTonemapFn = unsafe extern "C" fn(*mut c_void, i32) -> i32;

struct Api {
    _library: libloading::Library,
    open: OpenFn,
    open_stream: OpenStreamFn,
    info: InfoFn,
    next: NextFn,
    next_sound: NextFn,
    seek: SeekFn,
    /// Optional fast keyframe-only seek (additive on ABI 5; falls back to
    /// `seek` when loading an older dev shim).
    seek_keyframe: Option<SeekFn>,
    /// Optional CPU HDR -> sRGB tone mapping toggle (additive on ABI 5;
    /// opt-in for thumbnail contexts only so normal playback pays zero cost).
    set_hdr_tonemap: Option<SetHdrTonemapFn>,
    close: CloseFn,
    set_output: SetOutputFn,
}

/// The library file name on this platform.
pub(super) fn library_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "libquillvideo.dylib"
    } else if cfg!(target_os = "windows") {
        "quillvideo.dll"
    } else {
        "libquillvideo.so"
    }
}

/// Where the shim may live, most specific first.
fn candidates() -> Vec<PathBuf> {
    let name = library_name();
    let mut out: Vec<PathBuf> = std::env::var_os("QUILL_VIDEO_LIB")
        .map(PathBuf::from)
        .into_iter()
        .collect();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
    {
        out.push(dir.join(name));
        out.push(dir.join("lib").join(name));
        out.push(dir.join("../Frameworks").join(name));
        for ancestor in dir.ancestors() {
            let prefix = ancestor.join("vendor/ffmpeg/prefix");
            out.push(prefix.join("lib").join(name));
            out.push(prefix.join("bin").join(name));
        }
    }
    out
}

fn load_library(path: &Path) -> Result<libloading::Library, libloading::Error> {
    #[cfg(windows)]
    {
        // Resolve the shim's FFmpeg DLLs next to it, not only next to the exe
        // (a development build under vendor/ffmpeg/prefix/bin).
        use libloading::os::windows::{LOAD_WITH_ALTERED_SEARCH_PATH, Library};
        // SAFETY: only the owner-configured or bundled shim is loaded.
        unsafe { Library::load_with_flags(path, LOAD_WITH_ALTERED_SEARCH_PATH).map(Into::into) }
    }
    #[cfg(not(windows))]
    {
        crate::first_load::settle(path);
        // SAFETY: only the owner-configured or bundled shim is loaded.
        unsafe { libloading::Library::new(path) }
    }
}

/// Why no candidate loaded. A stale shim is the reason that matters: the
/// candidates after it (a missing file, a broken library) must not hide
/// it, or the decoder tests skip silently again.
struct LoadFailure {
    last: String,
    stale: Option<String>,
}

impl LoadFailure {
    fn new() -> Self {
        Self {
            last: format!("{} not found", library_name()),
            stale: None,
        }
    }

    fn failed(&mut self, reason: String) {
        self.last = reason;
    }

    fn stale(&mut self, reason: String) {
        if self.stale.is_none() {
            self.stale = Some(reason);
        }
    }

    fn reason(self) -> String {
        self.stale.unwrap_or(self.last)
    }
}

impl Api {
    fn load() -> Result<Self, String> {
        let mut failure = LoadFailure::new();
        for path in candidates() {
            if !path.is_file() {
                continue;
            }
            let library = match load_library(&path) {
                Ok(library) => library,
                Err(err) => {
                    failure.failed(format!("{}: {err}", path.display()));
                    continue;
                }
            };
            // SAFETY: the signatures match `quillvideo.h` at `ABI_VERSION`,
            // checked first; the library stays loaded for the process.
            unsafe {
                let Ok(version) = library.get::<unsafe extern "C" fn() -> i32>(b"qv_abi_version\0")
                else {
                    failure.failed(format!("{}: not a quillvideo library", path.display()));
                    continue;
                };
                // A shim built from older sources (a development build under
                // vendor/ffmpeg/prefix) must not hide a current one later in
                // the list.
                if version() != ABI_VERSION {
                    failure.stale(format!(
                        "{}: quillvideo ABI {} (expected {ABI_VERSION}), {STALE_HINT}",
                        path.display(),
                        version()
                    ));
                    continue;
                }
                let incompatible = |_| "incompatible quillvideo library".to_string();
                let open: OpenFn = *library.get(b"qv_open\0").map_err(incompatible)?;
                let open_stream: OpenStreamFn =
                    *library.get(b"qv_open_stream\0").map_err(incompatible)?;
                let info: InfoFn = *library.get(b"qv_info\0").map_err(incompatible)?;
                let next: NextFn = *library.get(b"qv_next\0").map_err(incompatible)?;
                let next_sound: NextFn = *library.get(b"qv_next_sound\0").map_err(incompatible)?;
                let seek: SeekFn = *library.get(b"qv_seek\0").map_err(incompatible)?;
                let seek_keyframe: Option<SeekFn> = library
                    .get::<SeekFn>(b"qv_seek_keyframe\0")
                    .ok()
                    .map(|sym| *sym);
                let set_hdr_tonemap: Option<SetHdrTonemapFn> = library
                    .get::<SetHdrTonemapFn>(b"qv_set_hdr_tonemap\0")
                    .ok()
                    .map(|sym| *sym);
                let close: CloseFn = *library.get(b"qv_close\0").map_err(incompatible)?;
                let set_output: SetOutputFn =
                    *library.get(b"qv_set_output\0").map_err(incompatible)?;
                return Ok(Self {
                    open,
                    open_stream,
                    info,
                    next,
                    next_sound,
                    seek,
                    seek_keyframe,
                    set_hdr_tonemap,
                    close,
                    set_output,
                    _library: library,
                });
            }
        }
        Err(failure.reason())
    }
}

static API: OnceLock<Result<Api, String>> = OnceLock::new();

fn api() -> Result<&'static Api, &'static str> {
    API.get_or_init(load_traced)
        .as_ref()
        .map_err(String::as_str)
}

/// `Api::load` (dlopen of the shim and its FFmpeg libraries), with
/// `QUILL_STARTUP_TRACE` marks that say whether the UI thread paid for it.
fn load_traced() -> Result<Api, String> {
    let ui_thread = std::thread::current().name() == Some("main");
    crate::startup_trace::mark(if ui_thread {
        "video-decoder-load-start-ui-thread"
    } else {
        "video-decoder-load-start-worker"
    });
    let api = Api::load();
    crate::startup_trace::mark(if ui_thread {
        "video-decoder-load-end-ui-thread"
    } else {
        "video-decoder-load-end-worker"
    });
    api
}

/// Whether the shim loaded, without loading it: `None` before the first
/// [`availability`] call has finished.
pub(super) fn loaded() -> Option<bool> {
    API.get().map(Result::is_ok)
}

/// Whether the in-process decoder is installed (and why not).
pub(super) fn availability() -> Result<(), &'static str> {
    api().map(|_| ())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StreamReadMode {
    Blocking,
    LocalOnly,
}

struct StreamIoContext {
    stream: Arc<StreamBuffer>,
    cursor: u64,
    cached_file: Option<(PathBuf, std::fs::File)>,
    mode: StreamReadMode,
    saw_unbuffered: bool,
}

unsafe extern "C" fn stream_read_cb(opaque: *mut c_void, buf: *mut u8, buf_size: i32) -> i32 {
    crate::thread_guard::ffi_boundary(QV_STREAM_ERR, || {
        if opaque.is_null() || buf.is_null() || buf_size <= 0 {
            return QV_STREAM_ERR;
        }
        // SAFETY: `opaque` is a live `StreamIoContext` owned by `FfiDemuxer`,
        // and FFmpeg drives `AVIOContext` from one decode thread at a time.
        let io = unsafe { &mut *opaque.cast::<StreamIoContext>() };
        // SAFETY: FFmpeg provides a writable buffer of `buf_size` bytes.
        let dst = unsafe { std::slice::from_raw_parts_mut(buf, buf_size as usize) };
        match io.mode {
            StreamReadMode::Blocking => {
                match io.stream.read_blocking(io.cursor, dst, &mut io.cached_file) {
                    Ok(0) => QV_STREAM_EOF,
                    Ok(n) => {
                        io.cursor = io.cursor.saturating_add(n as u64);
                        i32::try_from(n).unwrap_or(i32::MAX)
                    }
                    Err(_) => QV_STREAM_ERR,
                }
            }
            StreamReadMode::LocalOnly => {
                match io
                    .stream
                    .read_local_only(io.cursor, dst, &mut io.cached_file)
                {
                    LocalStreamRead::Eof => QV_STREAM_EOF,
                    LocalStreamRead::Data(n) => {
                        io.cursor = io.cursor.saturating_add(n as u64);
                        i32::try_from(n).unwrap_or(i32::MAX)
                    }
                    LocalStreamRead::Unbuffered => {
                        io.saw_unbuffered = true;
                        QV_STREAM_ERR
                    }
                    LocalStreamRead::Closed => QV_STREAM_ERR,
                }
            }
        }
    })
}

unsafe extern "C" fn stream_seek_cb(opaque: *mut c_void, offset: i64, whence: i32) -> i64 {
    crate::thread_guard::ffi_boundary(-1, || {
        if opaque.is_null() {
            return -1;
        }
        // SAFETY: `opaque` is a live `StreamIoContext` owned by `FfiDemuxer`.
        let io = unsafe { &mut *opaque.cast::<StreamIoContext>() };
        let total = io.stream.total_size();
        let whence = whence & !QV_SEEK_FORCE;
        if whence == QV_SEEK_SIZE {
            return i64::try_from(total).unwrap_or(-1);
        }
        let target: Option<i64> = match whence {
            0 => Some(offset),
            1 => i64::try_from(io.cursor)
                .ok()
                .and_then(|c| c.checked_add(offset)),
            2 => i64::try_from(total)
                .ok()
                .and_then(|t| t.checked_add(offset)),
            _ => None,
        };
        let Some(target) = target else {
            return -1;
        };
        let Ok(target_u64) = u64::try_from(target) else {
            return -1;
        };
        if target_u64 > total {
            return -1;
        }
        io.cursor = target_u64;
        target
    })
}

/// One open file in the shim.
pub(super) struct FfiDemuxer {
    api: &'static Api,
    ctx: *mut c_void,
    info: MediaInfo,
    /// Buffers NV12 pictures are packed into.
    nv12_pool: BufferPool,
    /// Buffers BGRA pictures are turned upright into.
    bgra_pool: BgraPool,
    /// Owned custom I/O state for progressive streaming (`open_stream`),
    /// freed after `qv_close`.
    stream_io: Option<*mut StreamIoContext>,
}

// SAFETY: a context is used by one thread at a time (the decode thread
// owns the demuxer); the shim keeps no thread-affine state.
unsafe impl Send for FfiDemuxer {}

fn codec_name(raw: &[u8; 24]) -> String {
    let end = raw.iter().position(|b| *b == 0).unwrap_or(raw.len());
    String::from_utf8_lossy(raw.get(..end).unwrap_or_default()).into_owned()
}

impl FfiDemuxer {
    pub(super) fn open(path: &Path, options: &OpenOptions) -> Result<Self, String> {
        let hw = if options.hardware { HW_ALLOWED } else { HW_OFF };
        Self::open_with(path, options, hw)
    }

    pub(super) fn open_stream(
        stream: Arc<StreamBuffer>,
        options: &OpenOptions,
    ) -> Result<Self, String> {
        Self::open_stream_with_mode(stream, options, StreamReadMode::Blocking)
    }

    pub(super) fn open_stream_local_only(
        stream: Arc<StreamBuffer>,
        options: &OpenOptions,
    ) -> Result<Self, String> {
        Self::open_stream_with_mode(stream, options, StreamReadMode::LocalOnly)
    }

    fn open_stream_with_mode(
        stream: Arc<StreamBuffer>,
        options: &OpenOptions,
        mode: StreamReadMode,
    ) -> Result<Self, String> {
        let api = api().map_err(str::to_string)?;
        let hw = if options.hardware { HW_ALLOWED } else { HW_OFF };
        let opts = QvOptions {
            max_width: i32::try_from(options.max_width).unwrap_or(i32::MAX),
            max_height: i32::try_from(options.max_height).unwrap_or(i32::MAX),
            threads: i32::try_from(options.threads).unwrap_or(0),
            want_audio: i32::from(options.want_audio),
            hw,
        };
        let io_ptr = Box::into_raw(Box::new(StreamIoContext {
            stream,
            cursor: 0,
            cached_file: None,
            mode,
            saw_unbuffered: false,
        }));
        let mut err = [0u8; 256];
        // SAFETY: `io_ptr` remains valid until `qv_close` finishes (or is
        // reclaimed immediately below if `qv_open_stream` returns null).
        let ctx = unsafe {
            (api.open_stream)(
                io_ptr.cast(),
                stream_read_cb,
                stream_seek_cb,
                &opts,
                err.as_mut_ptr().cast(),
                err.len() as i32,
            )
        };
        if ctx.is_null() {
            // SAFETY: `qv_open_stream` failed and no longer references `io_ptr`.
            unsafe { drop(Box::from_raw(io_ptr)) };
            let end = err.iter().position(|b| *b == 0).unwrap_or(err.len());
            let message = String::from_utf8_lossy(err.get(..end).unwrap_or_default()).into_owned();
            return Err(if message.is_empty() {
                "This video can't be played.".into()
            } else {
                message
            });
        }
        Ok(Self::finish_open(api, ctx, Some(io_ptr)))
    }

    #[cfg(test)]
    pub(super) fn open_stand_in(
        path: &Path,
        options: &OpenOptions,
        stand_in: StandIn,
    ) -> Result<Self, String> {
        let hw = match stand_in {
            StandIn::FailThirdPicture => HW_FAIL_THIRD_PICTURE,
            StandIn::FailThirdPictureAndReopen => HW_FAIL_THIRD_PICTURE_AND_REOPEN,
            StandIn::DrainFails => HW_FAIL_AT_END,
        };
        Self::open_with(path, options, hw)
    }

    fn open_with(path: &Path, options: &OpenOptions, hw: i32) -> Result<Self, String> {
        let api = api().map_err(str::to_string)?;
        let c_path = crate::ffi_path::c_path(path).ok_or("invalid video path")?;
        let opts = QvOptions {
            max_width: i32::try_from(options.max_width).unwrap_or(i32::MAX),
            max_height: i32::try_from(options.max_height).unwrap_or(i32::MAX),
            threads: i32::try_from(options.threads).unwrap_or(0),
            want_audio: i32::from(options.want_audio),
            hw,
        };
        let mut err = [0u8; 256];
        // SAFETY: valid NUL-terminated path, options struct and error buffer
        // of the stated length.
        let ctx = unsafe {
            (api.open)(
                c_path.as_ptr(),
                &opts,
                err.as_mut_ptr().cast(),
                err.len() as i32,
            )
        };
        if ctx.is_null() {
            let end = err.iter().position(|b| *b == 0).unwrap_or(err.len());
            let message = String::from_utf8_lossy(err.get(..end).unwrap_or_default()).into_owned();
            return Err(if message.is_empty() {
                "This video can't be played.".into()
            } else {
                message
            });
        }
        Ok(Self::finish_open(api, ctx, None))
    }

    fn finish_open(
        api: &'static Api,
        ctx: *mut c_void,
        stream_io: Option<*mut StreamIoContext>,
    ) -> Self {
        let mut raw = QvInfo::empty();
        // SAFETY: `ctx` is a live context; `raw` is a valid out pointer.
        unsafe { (api.info)(ctx, &mut raw) };
        let rotation = match raw.rotation {
            90 | 180 | 270 => raw.rotation as u32,
            _ => 0,
        };
        let (width, height) = if rotation % 180 == 90 {
            (raw.height, raw.width)
        } else {
            (raw.width, raw.height)
        };
        let info = MediaInfo {
            duration: (raw.duration.is_finite() && raw.duration > 0.0).then_some(raw.duration),
            frame_rate: raw.frame_rate.max(0.0),
            width: width.max(0) as u32,
            height: height.max(0) as u32,
            rotation,
            has_video: raw.has_video != 0,
            has_audio: raw.has_audio != 0 && raw.sample_rate > 0 && raw.channels > 0,
            sample_rate: raw.sample_rate.max(0) as u32,
            channels: raw.channels.clamp(0, 2) as u16,
            video_codec: codec_name(&raw.video_codec),
            audio_codec: codec_name(&raw.audio_codec),
            hardware: raw.hw != 0,
        };
        trace_decoder(&info, "opened");
        Self {
            api,
            ctx,
            info,
            nv12_pool: BufferPool::default(),
            bgra_pool: BgraPool::default(),
            stream_io,
        }
    }

    /// Turn BGRA pictures into `pool`'s buffers.
    pub(super) fn with_bgra_pool(mut self, pool: BgraPool) -> Self {
        self.bgra_pool = pool;
        self
    }

    /// Seek to the nearest keyframe at or before `secs` without decoding
    /// intermediate frames. Falls back to [`Demuxer::seek`] on older ABI-5
    /// shims that do not export `qv_seek_keyframe`.
    pub(super) fn seek_keyframe(&mut self, secs: f64) -> Result<(), String> {
        self.clear_unbuffered_flag();
        let target = secs.max(0.0);
        // SAFETY: `self.ctx` is a live context owned exclusively by this demuxer.
        let r = unsafe {
            match self.api.seek_keyframe {
                Some(seek_kf) => seek_kf(self.ctx, target),
                None => (self.api.seek)(self.ctx, target),
            }
        };
        if r < 0 {
            Err(format!("keyframe seek failed ({r})"))
        } else {
            Ok(())
        }
    }

    /// Enable or disable CPU PQ/HLG -> sRGB tone mapping on this context.
    /// Opt-in for thumbnail contexts only; no-op on older ABI-5 shims.
    pub(super) fn set_hdr_tonemap(&mut self, enable: bool) {
        if let Some(set_tm) = self.api.set_hdr_tonemap {
            // SAFETY: `self.ctx` is a live context owned exclusively by this demuxer.
            unsafe {
                let _ = set_tm(self.ctx, i32::from(enable));
            }
        }
    }

    pub(super) fn clear_unbuffered_flag(&mut self) {
        if let Some(io_ptr) = self.stream_io {
            // SAFETY: `io_ptr` is owned by `self` and accessed on one thread.
            unsafe { (*io_ptr).saw_unbuffered = false };
        }
    }

    pub(super) fn saw_unbuffered(&self) -> bool {
        self.stream_io.is_some_and(|io_ptr| {
            // SAFETY: `io_ptr` is owned by `self` and accessed on one thread.
            unsafe { (*io_ptr).saw_unbuffered }
        })
    }

    fn refresh_hardware_flag(&mut self) {
        if !self.info.hardware {
            return;
        }
        let mut raw = QvInfo::empty();
        // SAFETY: `ctx` is a live context; `raw` is a valid out pointer.
        unsafe { (self.api.info)(self.ctx, &mut raw) };
        if raw.hw == 0 {
            self.info.hardware = false;
            trace_decoder(&self.info, "fell back");
        }
    }

    fn sound(&self, item: &QvItem, pts: f64) -> AudioChunk {
        let channels = usize::from(self.info.channels.max(1));
        if item.samples <= 0 || item.data.is_null() {
            return AudioChunk {
                pts,
                samples: Vec::new(),
            };
        }
        let len = item.samples as usize * channels;
        // SAFETY: `samples * channels` interleaved f32 owned by the shim
        // until the next call; read unaligned to be safe.
        let samples = unsafe {
            let ptr = item.data.cast::<f32>();
            if ptr.is_aligned() {
                std::slice::from_raw_parts(ptr, len).to_vec()
            } else {
                (0..len).map(|i| ptr.add(i).read_unaligned()).collect()
            }
        };
        AudioChunk { pts, samples }
    }
}

fn trace_decoder(info: &MediaInfo, event: &str) {
    static ON: OnceLock<bool> = OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("QUILL_TRACE_VIDEO").is_some()) && info.has_video {
        let decoder = if info.hardware {
            "hardware"
        } else {
            "software"
        };
        eprintln!("VD,{event},{},{decoder}", info.video_codec);
    }
}

impl Demuxer for FfiDemuxer {
    fn info(&self) -> MediaInfo {
        self.info.clone()
    }

    fn next(&mut self) -> Result<Option<Item>, String> {
        let mut item = QvItem::empty();
        // SAFETY: live context, valid out pointer.
        let r = unsafe { (self.api.next)(self.ctx, &mut item) };
        if r == 0 {
            // A fallback at the end shows no later picture to note it on.
            self.refresh_hardware_flag();
            return Ok(None);
        }
        if r < 0 {
            self.refresh_hardware_flag();
            return Err(format!("decoding failed ({r})"));
        }
        let pts = if item.pts.is_finite() { item.pts } else { 0.0 };
        match item.kind {
            ITEM_VIDEO => {
                let frame = self.picture(&item, pts);
                self.refresh_hardware_flag();
                frame.map(|frame| Some(Item::Video(frame)))
            }
            ITEM_AUDIO => Ok(Some(Item::Audio(self.sound(&item, pts)))),
            other => Err(format!("unknown decoder item {other}")),
        }
    }

    fn next_sound(&mut self) -> Result<Option<AudioChunk>, String> {
        let mut item = QvItem::empty();
        // SAFETY: live context, valid out pointer.
        let r = unsafe { (self.api.next_sound)(self.ctx, &mut item) };
        if r < 0 {
            return Err(format!("decoding failed ({r})"));
        }
        let pts = if item.pts.is_finite() { item.pts } else { 0.0 };
        Ok((r > 0).then(|| self.sound(&item, pts)))
    }

    fn seek(&mut self, secs: f64) -> Result<(), String> {
        // SAFETY: live context.
        let r = unsafe { (self.api.seek)(self.ctx, secs.max(0.0)) };
        if r < 0 {
            Err(format!("seek failed ({r})"))
        } else {
            Ok(())
        }
    }

    fn set_output(&mut self, output: PixelOutput) {
        // SAFETY: live context; the shim checks the layout code. A refused
        // code leaves the layout as it was (BGRA at worst).
        let _ = unsafe { (self.api.set_output)(self.ctx, pixel_code(output)) };
    }
}

impl FfiDemuxer {
    /// The video item as an upright, tightly packed picture. Every length
    /// is checked ([`picture_layout`]) before a plane is read.
    fn picture(&mut self, item: &QvItem, pts: f64) -> Result<VideoFrame, String> {
        let started = crate::clock::Instant::now();
        let layout = picture_layout(
            item.format,
            (item.width, item.height),
            (item.stride, item.chroma_stride),
            (item.data.is_null(), item.chroma.is_null()),
        )?;
        let rotation = self.info.rotation;
        let (pixels, width, height) = match layout {
            PictureLayout::Bgra {
                width,
                height,
                stride,
                len,
            } => {
                // SAFETY: the shim hands out `height` rows `stride` bytes
                // apart (`len` spans them) that stay valid until the next
                // call on this context.
                let rows = unsafe { std::slice::from_raw_parts(item.data, len) };
                let (bgra, w, h) =
                    rotate_bgra(rows, width, height, stride, rotation, &self.bgra_pool);
                (Pixels::Bgra(bgra), w, h)
            }
            PictureLayout::Nv12 {
                width,
                height,
                stride,
                len,
                chroma_stride,
                chroma_len,
            } => {
                // SAFETY: as above for the luma plane (`len`) and the
                // chroma plane (`chroma_len`: `height / 2` rows
                // `chroma_stride` apart), both owned by the shim until the
                // next call.
                let (luma, chroma) = unsafe {
                    (
                        std::slice::from_raw_parts(item.data, len),
                        std::slice::from_raw_parts(item.chroma, chroma_len),
                    )
                };
                let malformed = "decoder returned a malformed picture";
                let mut bytes = self
                    .nv12_pool
                    .take(nv12_len(width, height).ok_or(malformed)?);
                let out = Arc::get_mut(&mut bytes).ok_or(malformed)?;
                let (w, h) = pack_nv12(
                    luma,
                    stride,
                    chroma,
                    chroma_stride,
                    (width, height),
                    rotation,
                    out,
                )
                .ok_or(malformed)?;
                self.nv12_pool.keep(&bytes);
                let color = YuvColor {
                    matrix: YuvMatrix::from_shim(item.matrix, height),
                    full_range: item.full_range != 0,
                };
                // Shared with the renderer without another copy.
                (Pixels::Nv12 { bytes, color }, w, h)
            }
        };
        if pixels.is_empty() {
            return Err("decoder returned a malformed picture".into());
        }
        let packed = u32::try_from(started.elapsed().as_micros()).unwrap_or(u32::MAX);
        let shim = u32::try_from(item.convert_us).unwrap_or(0);
        Ok(VideoFrame {
            pts,
            width,
            height,
            pixels,
            convert_us: shim.saturating_add(packed),
        })
    }
}

impl Drop for FfiDemuxer {
    fn drop(&mut self) {
        // SAFETY: closes the context exactly once before freeing `stream_io`.
        unsafe { (self.api.close)(self.ctx) };
        if let Some(io_ptr) = self.stream_io.take() {
            // SAFETY: `qv_close` has returned so FFmpeg no longer touches `io_ptr`.
            unsafe { drop(Box::from_raw(io_ptr)) };
        }
    }
}

#[cfg(test)]
mod load_tests {
    use super::{LoadFailure, STALE_HINT};

    #[test]
    fn a_stale_shim_stays_the_reason_after_later_failures() {
        let mut failure = LoadFailure::new();
        failure.stale(format!("vendor/ffmpeg/prefix/lib/x: ABI 3, {STALE_HINT}"));
        failure.failed("bin/x: cannot open shared object".into());
        assert!(failure.reason().contains(STALE_HINT));
    }

    #[test]
    fn without_a_stale_shim_the_last_failure_is_the_reason() {
        let mut failure = LoadFailure::new();
        failure.failed("a: broken".into());
        failure.failed("b: broken".into());
        assert_eq!(failure.reason(), "b: broken");
    }

    #[test]
    fn stream_seek_cb_handles_avseek_force_flag() {
        use super::{QV_SEEK_FORCE, QV_SEEK_SIZE, StreamIoContext, StreamReadMode, stream_seek_cb};
        use crate::ids::FileId;
        use crate::video_stream::StreamBuffer;

        let stream = StreamBuffer::new(FileId(1), 1024, "video/mp4");
        let mut io = StreamIoContext {
            stream,
            cursor: 100,
            cached_file: None,
            mode: StreamReadMode::Blocking,
            saw_unbuffered: false,
        };
        let ptr: *mut std::ffi::c_void = (&mut io as *mut StreamIoContext).cast();
        // SAFETY: `ptr` points to live `io` for the duration of this test.
        unsafe {
            assert_eq!(stream_seek_cb(ptr, 0, QV_SEEK_SIZE | QV_SEEK_FORCE), 1024);
            assert_eq!(
                stream_seek_cb(ptr, 250, /* SEEK_SET | */ QV_SEEK_FORCE),
                250
            );
            assert_eq!(stream_seek_cb(ptr, 50, 1 | QV_SEEK_FORCE), 300);
            assert_eq!(stream_seek_cb(ptr, -24, 2 | QV_SEEK_FORCE), 1000);
        }
    }
}
