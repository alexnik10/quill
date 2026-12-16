//! What sending a video needs from `ffprobe`/`ffmpeg`: the probes behind
//! `inputMessageVideo` and `inputMessageVideoNote`, the round video capture,
//! and the one frame extraction still used (webm stickers). Playing a video
//! is the job of the shared player (`ui/video_player`).
#![deny(clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

/// Dimensions and streaming hint for `inputVideo` (TDLib 1.8.67).
///
/// tdesktop probes with ffmpeg before `documentAttributeVideo`. Duration, width,
/// and height are required ints. `supports_streaming` is the sender hint levlam
/// describes: a `moov` atom at the start or end of an MPEG-4 file. Thumbnail
/// upload is skipped (`inputVideo.thumbnail` null); TDLib generates one for
/// small clips.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoProbe {
    pub duration: i32,
    pub width: i32,
    pub height: i32,
    pub supports_streaming: bool,
}

/// Square side and duration for `inputVideoNote` (TDLib 1.8.67).
///
/// `length` is width and height. The schema requires it positive and at most
/// 640. `duration` is seconds in 0–60. A non-square clip is not a round note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoNoteProbe {
    pub duration: i32,
    pub length: i32,
}

/// JPEG still for `inputVideoNote.thumbnail`. Width and height are the scaled
/// frame (schema: usually not above 320). Missing `ffmpeg` skips the upload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoNoteThumbnail {
    pub path: PathBuf,
    pub width: i32,
    pub height: i32,
}

/// Probe a user-picked round clip. Rejects landscape/portrait video, a side
/// above 640, and a duration above 60. Does not re-encode.
pub fn probe_local_video_note(path: &Path) -> Result<VideoNoteProbe, String> {
    let probe = probe_local_video(path)?;
    if probe.width != probe.height {
        return Err(crate::lang::tr(crate::lang::keys::Q_OPS_VIDEO_NOTE_NOT_SQUARE).to_string());
    }
    if !(1..=640).contains(&probe.width) {
        return Err(crate::lang::tr(crate::lang::keys::Q_OPS_VIDEO_NOTE_BAD_SIZE).to_string());
    }
    if !(0..=60).contains(&probe.duration) {
        return Err(crate::lang::tr(crate::lang::keys::Q_OPS_VIDEO_NOTE_BAD_DURATION).to_string());
    }
    Ok(VideoNoteProbe {
        duration: probe.duration,
        length: probe.width,
    })
}

/// Parent of video-note thumbnail scratch: `{media_cache_base}/video-note-thumbs`,
/// created 0700.
fn video_note_thumbnail_dir() -> PathBuf {
    crate::local_path::media_cache_base().join("video-note-thumbs")
}

/// First frame as JPEG, 240×240. `None` when ffmpeg is missing or the file
/// cannot be read — the schema says pass null to skip thumbnail uploading.
pub fn write_video_note_thumbnail(src: &Path) -> Option<VideoNoteThumbnail> {
    // Same shared `{temp}/quill-media-cache` tree the viewer-cache sweep
    // test deletes. Hold the lock for the whole write so a parallel sweep
    // cannot remove the directory mid-ffmpeg or recreate it under the
    // sweep test's absence check.
    #[cfg(test)]
    let _guard = crate::local_path::lock_shared_media_cache();
    let dir = video_note_thumbnail_dir();
    crate::local_path::secure_create_dir(&dir).ok()?;
    let nanos = crate::clock::SystemTime::now()
        .duration_since(crate::clock::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let dest = dir.join(format!("{}-{nanos}.jpg", std::process::id()));
    let mut command = crate::media_tools::command("ffmpeg");
    command
        .args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(src)
        .args(["-frames:v", "1", "-vf", "scale=240:240", "-q:v", "5"])
        .arg(&dest)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let status =
        crate::child_timeout::status_within(&mut command, crate::child_timeout::PROBE_LIMIT * 3)
            .ok()?;
    if !status.success() || !dest.is_file() {
        let _ = std::fs::remove_file(&dest);
        return None;
    }
    // Owner-only thumbnail (defense in depth; the 0700 parent is the barrier).
    let _ = crate::local_path::restrict_file(&dest);
    Some(VideoNoteThumbnail {
        path: dest,
        width: 240,
        height: 240,
    })
}

/// Read duration, width, and height from a user-picked local video.
/// Prefers `ffprobe` (same ffmpeg family as playback). Stream duration is used
/// when it is a number; `N/A` or a missing stream duration falls back to
/// `format.duration`. MPEG-4 `mvhd` / `tkhd` boxes are only a last resort.
pub fn probe_local_video(path: &Path) -> Result<VideoProbe, String> {
    if !is_playable_video("", path) {
        return Err(crate::lang::tr(crate::lang::keys::Q_OPS_VIDEO_UNSUPPORTED).to_string());
    }
    let supports_streaming = mpeg4_has_moov(path);
    if let Some(probe) = probe_with_ffprobe(path, supports_streaming) {
        return Ok(probe);
    }
    if let Some(probe) = probe_mp4_boxes(path, supports_streaming) {
        return Ok(probe);
    }
    Err(crate::lang::tr(crate::lang::keys::Q_OPS_VIDEO_COULD_NOT_READ).to_string())
}

pub(crate) fn probe_with_ffprobe(path: &Path, supports_streaming: bool) -> Option<VideoProbe> {
    let mut command = crate::media_tools::command("ffprobe");
    command
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height,duration:format=duration",
            "-of",
            "json",
        ])
        .arg(path);
    let output =
        crate::child_timeout::output_within(&mut command, crate::child_timeout::PROBE_LIMIT)
            .ok()?;
    if !output.status.success() {
        return None;
    }
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    probe_from_ffprobe_json(&value, supports_streaming)
}

/// Width and height come from the first video stream. Duration prefers that
/// stream, then `format.duration` when the stream value is missing or `N/A`
/// (common for some WebM and Matroska files).
fn probe_from_ffprobe_json(
    value: &serde_json::Value,
    supports_streaming: bool,
) -> Option<VideoProbe> {
    let stream = value.get("streams")?.get(0)?;
    let width = stream.get("width")?.as_i64()?;
    let height = stream.get("height")?.as_i64()?;
    let duration = json_seconds(stream.get("duration")).or_else(|| {
        json_seconds(
            value
                .get("format")
                .and_then(|format| format.get("duration")),
        )
    })?;
    finish_probe(duration, width, height, supports_streaming)
}

fn json_seconds(value: Option<&serde_json::Value>) -> Option<f64> {
    let value = value?;
    if value.is_null() {
        return None;
    }
    if let Some(number) = value.as_f64() {
        return number.is_finite().then_some(number);
    }
    let text = value.as_str()?.trim();
    if text.is_empty() || text.eq_ignore_ascii_case("N/A") {
        return None;
    }
    text.parse::<f64>().ok().filter(|number| number.is_finite())
}

fn probe_mp4_boxes(path: &Path, supports_streaming: bool) -> Option<VideoProbe> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > 32 * 1024 * 1024 {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let mut offset = 0usize;
    let mut movie: Option<(u32, u32)> = None;
    let mut track: Option<(i64, i64)> = None;
    while let Some((size, kind, body)) = read_box(&bytes, offset) {
        if kind == b"moov" {
            walk_moov(body, &mut movie, &mut track);
        }
        offset += size;
    }
    let (timescale, duration) = movie?;
    let (width, height) = track?;
    if timescale == 0 {
        return None;
    }
    let seconds = duration as f64 / f64::from(timescale);
    finish_probe(seconds, width, height, supports_streaming)
}

/// The ISO box at `offset`: its total size, type and body. `None` when the
/// header is cut off or the size is below 8 or runs past the data.
fn read_box(data: &[u8], offset: usize) -> Option<(usize, &[u8], &[u8])> {
    let head = data.get(offset..offset.checked_add(8)?)?;
    let (size_bytes, kind) = head.split_at(4);
    let size = u32::from_be_bytes(size_bytes.try_into().ok()?) as usize;
    if size < 8 {
        return None;
    }
    let body = data.get(offset + 8..offset.checked_add(size)?)?;
    Some((size, kind, body))
}

/// Four big-endian bytes at `at`.
fn be_u32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        data.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn walk_moov(data: &[u8], movie: &mut Option<(u32, u32)>, track: &mut Option<(i64, i64)>) {
    let mut offset = 0usize;
    while let Some((size, kind, body)) = read_box(data, offset) {
        if kind == b"mvhd" {
            *movie = parse_mvhd(body);
        } else if kind == b"trak"
            && track.is_none()
            && let Some(size) = find_tkhd(body)
        {
            *track = Some(size);
        }
        offset += size;
    }
}

fn find_tkhd(data: &[u8]) -> Option<(i64, i64)> {
    let mut offset = 0usize;
    while let Some((size, kind, body)) = read_box(data, offset) {
        if kind == b"tkhd" {
            return parse_tkhd(body);
        }
        if (kind == b"mdia" || kind == b"minf" || kind == b"stbl")
            && let Some(found) = find_tkhd(body)
        {
            return Some(found);
        }
        offset += size;
    }
    None
}

fn parse_mvhd(body: &[u8]) -> Option<(u32, u32)> {
    let version = *body.first()?;
    if version == 0 && body.len() >= 20 {
        let timescale = be_u32(body, 12)?;
        let duration = be_u32(body, 16)?;
        Some((timescale, duration))
    } else if version == 1 && body.len() >= 32 {
        let timescale = be_u32(body, 20)?;
        let duration = u64::from_be_bytes(body.get(24..32)?.try_into().ok()?) as u32;
        Some((timescale, duration))
    } else {
        None
    }
}

fn parse_tkhd(body: &[u8]) -> Option<(i64, i64)> {
    let version = *body.first()?;
    let (width, height) = if version == 0 && body.len() >= 84 {
        (be_u32(body, 76)?, be_u32(body, 80)?)
    } else if version == 1 && body.len() >= 96 {
        (be_u32(body, 88)?, be_u32(body, 92)?)
    } else {
        return None;
    };
    let width = i64::from(width as i32) >> 16;
    let height = i64::from(height as i32) >> 16;
    if width <= 0 || height <= 0 {
        return None;
    }
    Some((width, height))
}

fn finish_probe(
    seconds: f64,
    width: i64,
    height: i64,
    supports_streaming: bool,
) -> Option<VideoProbe> {
    if !(width > 0 && height > 0 && width <= i32::MAX as i64 && height <= i32::MAX as i64) {
        return None;
    }
    if !seconds.is_finite() || seconds < 0.0 {
        return None;
    }
    let rounded = seconds.round() as i64;
    let duration = if seconds > 0.0 && rounded == 0 {
        1
    } else {
        i32::try_from(rounded).unwrap_or(i32::MAX)
    };
    Some(VideoProbe {
        duration,
        width: width as i32,
        height: height as i32,
        supports_streaming,
    })
}

/// True when an MPEG-4 `moov` box is present. That is the layout official
/// clients mark with `supports_streaming` (moov at the start or the end).
fn mpeg4_has_moov(path: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let Ok(len) = file.metadata().map(|meta| meta.len()) else {
        return false;
    };
    let mut offset = 0u64;
    let mut header = [0u8; 8];
    while offset + 8 <= len {
        if file.seek(SeekFrom::Start(offset)).is_err() || file.read_exact(&mut header).is_err() {
            return false;
        }
        let size32 = u32::from_be_bytes(header[0..4].try_into().unwrap_or([0; 4]));
        let size = if size32 == 1 {
            let mut ext = [0u8; 8];
            if file.read_exact(&mut ext).is_err() {
                return false;
            }
            u64::from_be_bytes(ext)
        } else if size32 == 0 {
            len - offset
        } else {
            u64::from(size32)
        };
        if size < 8 || offset.saturating_add(size) > len {
            return false;
        }
        if &header[4..8] == b"moov" {
            return true;
        }
        offset += size;
    }
    false
}

fn is_playable_video(mime: &str, path: &Path) -> bool {
    let mime = mime.to_ascii_lowercase();
    if mime.starts_with("video/") {
        return true;
    }
    matches!(
        path.extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.to_ascii_lowercase())
            .as_deref(),
        Some("mp4" | "mov" | "m4v" | "webm" | "mkv")
    )
}

/// Frames an ffmpeg run wrote (the webm sticker decoder, `sticker_playback`).
#[derive(Debug)]
pub struct ViewerFrames {
    pub frames: Vec<PathBuf>,
    pub fps: f64,
}

/// A cancelable ffmpeg extraction, shared by the worker that runs it and
/// the UI that may abandon it (viewer closed or stepped). One value under
/// one lock, so a cancel never races the child's publication. The worker
/// owns the child and blocks waiting for it; cancel only needs its kill.
#[derive(Default)]
pub struct Extraction {
    stage: std::sync::Mutex<ExtractionStage>,
    /// Signalled when the child is published (tests wait on it).
    published: std::sync::Condvar,
}

#[derive(Default)]
enum ExtractionStage {
    /// Not started, or the worker has not published its child yet, or it
    /// ended.
    #[default]
    NoChild,
    /// The worker published its child and waits for it; `cancel` kills it.
    /// The worker leaves this stage before it reaps the child, so the kill
    /// never reaches a process id that was given away.
    Spawned(ChildKill),
    /// Abandoned: a child still to be published is killed on arrival, and
    /// the worker reports the cancellation.
    Cancelled,
}

/// What it takes to kill a running child from another thread than the one
/// waiting on it.
#[derive(Clone, Copy)]
struct ChildKill {
    #[cfg(unix)]
    pid: u32,
    #[cfg(windows)]
    handle: usize,
}

impl ChildKill {
    fn of(child: &std::process::Child) -> Self {
        #[cfg(windows)]
        let handle = {
            use std::os::windows::io::AsRawHandle;
            child.as_raw_handle() as usize
        };
        Self {
            #[cfg(unix)]
            pid: child.id(),
            #[cfg(windows)]
            handle,
        }
    }

    /// Kills the child. Only called while the extraction's stage is
    /// `Spawned`: the child is running or exited and not yet reaped, so its
    /// id (or handle) is still its own.
    fn kill(self) {
        #[cfg(unix)]
        if let Ok(pid) = i32::try_from(self.pid) {
            // SAFETY: a plain signal to a child of ours that is not yet
            // reaped (see above), so the pid cannot belong to another process.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
        #[cfg(windows)]
        // SAFETY: the process handle stays valid while the worker holds the
        // `Child`, which it does until after it leaves `Spawned`.
        unsafe {
            windows_sys::Win32::System::Threading::TerminateProcess(
                self.handle as windows_sys::Win32::Foundation::HANDLE,
                1,
            );
        }
    }
}

impl Extraction {
    /// A poisoned lock still guards the stage: take it back rather than
    /// leave ffmpeg running.
    fn stage(&self) -> std::sync::MutexGuard<'_, ExtractionStage> {
        self.stage.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Abandon the run: a running ffmpeg is killed, and the worker that
    /// waits on it reaps it and reports the cancellation.
    pub fn cancel(&self) {
        let mut stage = self.stage();
        if let ExtractionStage::Spawned(kill) =
            std::mem::replace(&mut *stage, ExtractionStage::Cancelled)
        {
            kill.kill();
        }
    }

    pub fn is_cancelled(&self) -> bool {
        matches!(*self.stage(), ExtractionStage::Cancelled)
    }

    /// An ffmpeg is running (tests).
    #[cfg(test)]
    fn is_running(&self) -> bool {
        matches!(*self.stage(), ExtractionStage::Spawned(_))
    }

    /// Blocks until the child is published or the run is cancelled (tests).
    #[cfg(test)]
    fn wait_until_running(&self) -> bool {
        let stage = self.stage();
        let stage = self
            .published
            .wait_while(stage, |stage| matches!(stage, ExtractionStage::NoChild))
            .unwrap_or_else(|p| p.into_inner());
        matches!(*stage, ExtractionStage::Spawned(_))
    }
}

const EXTRACTION_CANCELLED: &str = "ffmpeg extraction was cancelled";

/// Blocks until `child` has exited, without reaping it (so its id stays its
/// own until the caller reaps).
#[cfg(all(unix, not(target_os = "openbsd")))]
fn wait_until_exited(child: &std::process::Child) {
    // `libc::id_t` is `u32` on Linux/macOS and `i64` on FreeBSD.
    #[allow(clippy::useless_conversion)]
    let pid: libc::id_t = child.id().into();
    loop {
        // SAFETY: `info` is plain data the call fills in, and the pid is a
        // child of ours that has not been reaped.
        let waited = unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            libc::waitid(libc::P_PID, pid, &mut info, libc::WEXITED | libc::WNOWAIT)
        };
        if waited == 0 || std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted
        {
            return;
        }
    }
}

/// OpenBSD has no `waitid`; watch `EVFILT_PROC` / `NOTE_EXIT` through `kqueue`
/// so the child is awaited without reaping it (keeping `ChildKill`'s pid valid).
#[cfg(target_os = "openbsd")]
fn wait_until_exited(child: &std::process::Child) {
    // SAFETY: `kqueue()` takes no pointers and returns a fresh fd or -1.
    let kq = unsafe { libc::kqueue() };
    if kq < 0 {
        return;
    }
    let change = libc::kevent {
        ident: child.id() as libc::uintptr_t,
        filter: libc::EVFILT_PROC,
        flags: libc::EV_ADD | libc::EV_ONESHOT,
        fflags: libc::NOTE_EXIT,
        data: 0,
        udata: std::ptr::null_mut(),
    };
    let mut event: libc::kevent = unsafe {
        // SAFETY: `kevent` is plain C data written by the kernel.
        std::mem::zeroed()
    };
    loop {
        // SAFETY: `kq` is our valid kqueue fd; `change` and `event` are valid
        // single-element pointers with counts of 1; null timeout blocks.
        let rc = unsafe { libc::kevent(kq, &change, 1, &mut event, 1, std::ptr::null()) };
        if rc >= 0 || std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            break;
        }
    }
    // SAFETY: `kq` is the valid fd returned above and is closed once here.
    unsafe {
        libc::close(kq);
    }
}

fn wait_for_cancelable_child(
    command: &mut Command,
    extraction: &Extraction,
) -> Result<std::process::ExitStatus, String> {
    if extraction.is_cancelled() {
        return Err(EXTRACTION_CANCELLED.to_string());
    }
    let mut child = command.spawn().map_err(|err| {
        eprintln!("quill: could not start ffmpeg: {err}");
        crate::lang::tr(crate::lang::keys::Q_OPS_VIDEO_PLAYBACK_NEEDS_FFMPEG).to_string()
    })?;
    // Publish how to kill the running child so the UI can abandon the
    // extraction; this thread keeps the child and blocks waiting for it.
    {
        let mut stage = extraction.stage();
        if matches!(*stage, ExtractionStage::Cancelled) {
            // Abandoned between spawn and publish: kill our own child
            // instead of orphaning it.
            drop(stage);
            let _ = child.kill();
            let _ = child.wait();
            return Err(EXTRACTION_CANCELLED.to_string());
        }
        *stage = ExtractionStage::Spawned(ChildKill::of(&child));
        extraction.published.notify_all();
    }
    // Wait for the exit without reaping (unix), so a kill from the UI stays
    // safe until the stage is left below.
    #[cfg(unix)]
    let (cancelled, waited) = {
        wait_until_exited(&child);
        (leave_spawned(extraction), child.wait())
    };
    // Windows has no wait that keeps the handle valid and reaps later: the
    // handle stays valid until `child` drops, so wait, then leave.
    #[cfg(windows)]
    let (cancelled, waited) = {
        let waited = child.wait();
        (leave_spawned(extraction), waited)
    };
    #[cfg(not(any(unix, windows)))]
    let (cancelled, waited) = {
        let waited = child.wait();
        (leave_spawned(extraction), waited)
    };
    if cancelled {
        // Cancelled: the killer's signal ended the child and it is reaped
        // here. (The UI drops stale completions by epoch instead of showing
        // an error.)
        return Err(EXTRACTION_CANCELLED.to_string());
    }
    waited.map_err(|err| err.to_string())
}

/// The worker is done with its child: the stage goes back to `NoChild`,
/// unless the run was cancelled meanwhile (reported as `true`).
fn leave_spawned(extraction: &Extraction) -> bool {
    let mut stage = extraction.stage();
    if matches!(*stage, ExtractionStage::Cancelled) {
        return true;
    }
    *stage = ExtractionStage::NoChild;
    false
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn extract_frames(
    src: &Path,
    cache_dir: &Path,
    fps: f64,
    width: i32,
    max_frames: i32,
    extraction: Option<&Extraction>,
    input_decoder: Option<&str>,
) -> Result<Vec<PathBuf>, String> {
    crate::local_path::secure_create_dir(cache_dir).map_err(|err| err.to_string())?;
    let pattern = cache_dir.join("frame-%03d.png");
    let mut command = crate::media_tools::command("ffmpeg");
    command.args(["-y", "-hide_banner", "-loglevel", "error"]);
    if let Some(decoder) = input_decoder {
        command.args(["-c:v", decoder]);
    }
    command
        .arg("-i")
        .arg(src)
        .args([
            "-vf",
            &format!("fps={fps:.2},scale={width}:{width}:force_original_aspect_ratio=decrease"),
            "-frames:v",
            &max_frames.to_string(),
        ])
        .arg(&pattern)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let status = match extraction {
        Some(extraction) => wait_for_cancelable_child(&mut command, extraction)?,
        None => crate::child_timeout::status_within(
            &mut command,
            crate::child_timeout::transcode_limit(f64::from(max_frames) / fps.max(0.01)),
        )
        .map_err(|err| {
            if crate::child_timeout::is_timeout(&err) {
                crate::lang::tr(crate::lang::keys::Q_OPS_VIDEO_TOOL_TOOK_TOO_LONG).to_string()
            } else {
                eprintln!("quill: could not run ffmpeg: {err}");
                crate::lang::tr(crate::lang::keys::Q_OPS_VIDEO_PLAYBACK_NEEDS_FFMPEG).to_string()
            }
        })?,
    };
    if !status.success() {
        return Err(crate::lang::tr(crate::lang::keys::Q_OPS_VIDEO_COULD_NOT_READ).to_string());
    }
    let mut frames: Vec<PathBuf> = std::fs::read_dir(cache_dir)
        .map_err(|err| {
            eprintln!("quill: could not list extracted frames: {err}");
            crate::lang::tr(crate::lang::keys::Q_OPS_VIDEO_COULD_NOT_READ).to_string()
        })?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        })
        .collect();
    frames.sort();
    // Owner-only frame files (defense in depth; the 0700 parent is the barrier).
    for frame in &frames {
        let _ = crate::local_path::restrict_file(frame);
    }
    Ok(frames)
}

/// TGX `RecordAudioVideoController`: round video-note capture resolution —
/// 480px with "Record HQ Round Videos" on, 280px otherwise.
pub fn round_video_size(hq: bool) -> i32 {
    if hq { 480 } else { 280 }
}

/// Finished camera capture ready for `inputMessageVideoNote`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoNoteDraft {
    /// Square, transcoded MP4 ready to send.
    pub path: PathBuf,
    pub duration_secs: i32,
    /// Square side in pixels (`inputVideoNote.length`).
    pub length: i32,
    /// First-frame still, made by `VideoNoteCapture::finish` on its
    /// background task so sending never waits for ffmpeg.
    pub thumbnail: Option<VideoNoteThumbnail>,
}

/// Side of the live camera preview frames, in pixels (BGRA).
pub const ROUND_PREVIEW_SIDE: u32 = 360;

/// tdesktop `RoundVideoRecorder` `kMaxDuration`.
pub const ROUND_MAX_SECS: i32 = 60;

/// The newest camera preview frame: a sequence number and BGRA pixels.
pub type PreviewFrame = Arc<Mutex<(u64, Vec<u8>)>>;

/// In-progress round video-note camera capture (tdesktop
/// `RoundVideoRecorder`): ffmpeg records the camera and
/// microphone picked in the call menu (else the defaults), center-crops to a square and mirrors it (selfie view, as
/// tdesktop sends it), encodes H.264 + AAC, and streams small BGRA
/// frames back for the live round preview.
pub struct VideoNoteCapture {
    path: PathBuf,
    log: PathBuf,
    started: crate::clock::Instant,
    capture: Capture,
    preview: PreviewFrame,
    size: i32,
}

/// Where a capture is: recording, stopped (ffmpeg exited by itself or was
/// stopped), or finished (its clip was handed over, so dropping it leaves
/// the clip alone).
enum Capture {
    Recording(std::process::Child),
    Stopped,
    Finished,
}

impl VideoNoteCapture {
    /// Start recording. Fails when there is no camera or ffmpeg is missing.
    pub fn start(hq: bool, choice: &crate::capture_choice::CaptureChoice) -> Result<Self, String> {
        if !crate::media_tools::is_installed("ffmpeg") {
            return Err(crate::media_tools::ffmpeg_missing_message("Video messages"));
        }
        let input = crate::media_tools::capture_input(choice)?;
        let path = crate::voice::capture_path("video-note", "mp4");
        let log = path.with_extension("log");
        let log_file = std::fs::File::create(&log).map_err(|err| err.to_string())?;
        let size = round_video_size(hq);
        let preview = ROUND_PREVIEW_SIDE;
        let started = crate::video_encoder::h264_job(
            "Video messages",
            &round_capture_args(&input, size, &path),
            size.unsigned_abs().saturating_mul(size.unsigned_abs()),
        )
        .and_then(|job| {
            crate::media_tools::spawn_capture(
                &job.program,
                &job.args,
                Stdio::piped(),
                Stdio::from(log_file),
            )
            .map_err(|err| {
                eprintln!("quill: could not start the round video recorder: {err}");
                crate::lang::tr(crate::lang::keys::Q_OPS_VIDEO_RECORDER_START_FAILED).to_string()
            })
        });
        let mut child = match started {
            Ok(child) => child,
            Err(err) => {
                let _ = std::fs::remove_file(&log);
                return Err(err);
            }
        };
        let frames: PreviewFrame = Arc::default();
        if let Some(mut stdout) = child.stdout.take() {
            let frames = frames.clone();
            // No thread: the recording still works, without a preview.
            let _ = crate::thread_guard::spawn_guarded("quill-round-preview", move || {
                use std::io::Read;
                let mut frame = vec![0u8; (preview * preview * 4) as usize];
                while stdout.read_exact(&mut frame).is_ok() {
                    if let Ok(mut latest) = frames.lock() {
                        latest.0 += 1;
                        latest.1.clone_from(&frame);
                    }
                }
            });
        }
        Ok(Self {
            path,
            log,
            started: crate::clock::Instant::now(),
            capture: Capture::Recording(child),
            preview: frames,
            size,
        })
    }

    pub fn elapsed_secs(&self) -> i32 {
        self.started
            .elapsed()
            .as_secs()
            .min(u64::from(i32::MAX as u32)) as i32
    }

    /// How long until the capture reaches the 60 s limit.
    pub fn time_left(&self) -> std::time::Duration {
        std::time::Duration::from_secs(ROUND_MAX_SECS as u64).saturating_sub(self.started.elapsed())
    }

    /// Recording progress toward the 60 s limit, `0.0..=1.0`.
    pub fn progress(&self) -> f32 {
        (self.started.elapsed().as_secs_f32() / ROUND_MAX_SECS as f32).min(1.0)
    }

    /// The newest camera frame, `ROUND_PREVIEW_SIDE`² BGRA, with its
    /// sequence number (0 until the camera delivers).
    pub fn preview(&self) -> PreviewFrame {
        self.preview.clone()
    }

    /// Once ffmpeg has exited by itself: `Ok` when it reached the time
    /// limit with a clip, otherwise why it stopped (no camera access…).
    pub fn ended(&mut self) -> Option<Result<(), String>> {
        let Capture::Recording(child) = &mut self.capture else {
            return None;
        };
        let status = child.try_wait().ok().flatten()?;
        self.capture = Capture::Stopped;
        let recorded = std::fs::metadata(&self.path).is_ok_and(|meta| meta.len() > 0);
        Some(if status.success() && recorded {
            Ok(())
        } else {
            Err(crate::media_tools::capture_failure(&self.log, true))
        })
    }

    pub fn discard(mut self) {
        self.stop_child(false);
        let _ = std::fs::remove_file(&self.path);
    }

    /// Stop recording and keep the clip when it is a valid round video.
    pub fn finish(mut self) -> Result<VideoNoteDraft, String> {
        self.stop_child(true);
        let len = std::fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
        if len == 0 || !self.path.is_file() {
            let reason = crate::media_tools::capture_failure(&self.log, true);
            let _ = std::fs::remove_file(&self.path);
            let _ = std::fs::remove_file(&self.log);
            return Err(reason);
        }
        let _ = std::fs::remove_file(&self.log);
        let probe = match probe_local_video(&self.path) {
            Ok(probe) => probe,
            Err(err) => {
                let _ = std::fs::remove_file(&self.path);
                eprintln!("quill: recorded round clip unreadable: {err}");
                return Err(
                    crate::lang::tr(crate::lang::keys::Q_OPS_VIDEO_CLIP_UNREADABLE).to_string(),
                );
            }
        };
        if probe.width != probe.height || probe.width != self.size {
            let _ = std::fs::remove_file(&self.path);
            return Err(
                crate::lang::tr(crate::lang::keys::Q_OPS_VIDEO_CLIP_NOT_SQUARE).to_string(),
            );
        }
        let thumbnail = write_video_note_thumbnail(&self.path);
        self.capture = Capture::Finished;
        Ok(VideoNoteDraft {
            path: self.path.clone(),
            duration_secs: probe.duration.clamp(1, ROUND_MAX_SECS),
            length: probe.width,
            thumbnail,
        })
    }

    fn stop_child(&mut self, graceful: bool) {
        if let Capture::Recording(child) = &mut self.capture {
            crate::media_tools::stop_capture(child, graceful);
            self.capture = Capture::Stopped;
        }
    }
}

/// ffmpeg arguments for a round capture from `input`: the square,
/// mirrored `size`² clip to `path`, and `ROUND_PREVIEW_SIDE`² BGRA preview
/// frames on stdout.
fn round_capture_args(
    input: &crate::media_tools::CaptureInput,
    size: i32,
    path: &Path,
) -> Vec<String> {
    let preview = ROUND_PREVIEW_SIDE;
    let filter = format!(
        // AVFoundation reports no frame rate (a 1 MHz time base), which an
        // MP4 would take as its constant rate: `fps` pins 30.
        "[{video}]crop='min(iw,ih)':'min(iw,ih)',hflip,fps=30,split=2[rec][pv];\
         [rec]scale={size}:{size},format=yuv420p[out];\
         [pv]scale={preview}:{preview},format=bgra[preview]",
        video = input.video,
    );
    let mut args: Vec<String> = ["-y", "-hide_banner", "-loglevel", "error"]
        .map(String::from)
        .to_vec();
    // Windows stops a capture by writing `q` to ffmpeg's stdin; elsewhere
    // stdin is closed and SIGINT stops it.
    if !cfg!(windows) {
        args.push("-nostdin".into());
    }
    args.push("-t".into());
    args.push(ROUND_MAX_SECS.to_string());
    args.extend(input.args.iter().cloned());
    for arg in [
        "-filter_complex",
        &filter,
        "-map",
        "[out]",
        "-map",
        input.audio,
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-crf",
        "24",
        "-c:a",
        "aac",
        "-b:a",
        "64k",
        "-ac",
        "1",
        "-movflags",
        "+faststart",
    ] {
        args.push(arg.to_string());
    }
    args.push(path.to_string_lossy().into_owned());
    for arg in ["-map", "[preview]", "-f", "rawvideo", "pipe:1"] {
        args.push(arg.to_string());
    }
    args
}

impl Drop for VideoNoteCapture {
    fn drop(&mut self) {
        self.stop_child(false);
        let _ = std::fs::remove_file(&self.log);
        // A capture dropped without `finish` leaves no clip behind.
        if !matches!(self.capture, Capture::Finished) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests;
