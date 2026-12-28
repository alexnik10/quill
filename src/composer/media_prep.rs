//! Everything a media send reads from its files before the request can be
//! built: the scaled copy of a large photo, a video's duration and size, a
//! round video's probe and thumbnail, a GIF's size. These run `ffprobe` and
//! `ffmpeg`, so they belong on a background thread: the composer prepares a
//! snapshot there ([`PreparedMedia::prepare`]), then the driver builds the
//! request from the result without starting a process.
//!
//! A snapshot that carries no [`PreparedMedia`] still works: the driver
//! reads the files itself (tests, share and link sends), each child bounded
//! by a timeout (`child_timeout`).
#![deny(clippy::indexing_slicing)]

use super::{
    AttachmentKind, ComposerAttachment, ComposerSnapshot, MediaSendOptions, PhotoScaleTimedOut,
    SendContent,
};
use crate::clock::Instant;
use crate::video::{VideoNoteProbe, VideoNoteThumbnail, VideoProbe};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// All the files of one send together (every snapshot of it) may take this
/// long to prepare, over each child's own limit: no new file is started once
/// it has passed. A stalled network share would otherwise hold a ten photo
/// album for minutes.
pub const PREP_BUDGET: Duration = Duration::from_secs(180);

/// Why a send could not be prepared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrepareError {
    /// A video's duration or size could not be read.
    Video,
    /// A file picked as a round video is not one (not square, too long).
    VideoNote,
    /// Preparing took longer than [`PREP_BUDGET`].
    TimedOut,
    /// A file cannot be sent as picked.
    Unreadable,
}

/// A round video's probe and the first frame made for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedNote {
    pub probe: VideoNoteProbe,
    pub thumbnail: Option<VideoNoteThumbnail>,
}

/// Duration and size of a GIF; zeros when the file could not be read (TDLib
/// reads the real values from the file).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AnimationSize {
    pub duration: i32,
    pub width: i32,
    pub height: i32,
}

/// What was read from one file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PreparedFile {
    /// The path a photo goes out with: itself, or the scaled copy.
    pub send_path: Option<String>,
    /// A video sent as a video (alone, in an album or as paid media).
    pub video: Option<VideoProbe>,
    pub note: Option<PreparedNote>,
    /// A video sent alone as a GIF.
    pub animation: Option<AnimationSize>,
    /// The picture that goes with a video or GIF (`inputThumbnail`). `None`
    /// when no frame could be decoded: the message goes without one.
    pub thumbnail: Option<VideoNoteThumbnail>,
}

/// The prepared files of one snapshot, by the path the user picked.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PreparedMedia {
    files: HashMap<PathBuf, PreparedFile>,
}

/// The path a file goes out with. A photo is scaled to the limit of the
/// "High Quality" choice first (`photo_for_send`: blocks on ffmpeg), anything
/// else goes as picked. `None` when the picked path is not one to send.
pub fn send_path_for(attachment: &ComposerAttachment, media: MediaSendOptions) -> Option<String> {
    send_path_scaled(attachment, media).ok().flatten()
}

/// [`send_path_for`] for the background prepare: a scale that ran out of
/// time is an error (the user is told) instead of a silent fall back to the
/// unscaled original. `Ok(None)`: the picked path is not one to send.
fn send_path_scaled(
    attachment: &ComposerAttachment,
    media: MediaSendOptions,
) -> Result<Option<String>, PrepareError> {
    let Some(path) = attachment.send_path_str() else {
        return Ok(None);
    };
    if attachment.kind != AttachmentKind::Photo {
        return Ok(Some(path));
    }
    let prepared = super::scaled_photo_for_send(attachment.photo_file(), media.hd_photos)
        .map_err(|PhotoScaleTimedOut| PrepareError::TimedOut)?;
    if prepared == attachment.path {
        Ok(Some(path))
    } else {
        Ok(Some(prepared.to_string_lossy().into_owned()))
    }
}

impl PreparedMedia {
    /// Read the files of `snapshot`. Blocks (ffprobe, ffmpeg): run it off
    /// the UI thread. `started` is when the send's preparing began, shared
    /// by all its snapshots: [`PREP_BUDGET`] counts from it.
    pub fn prepare(snapshot: &ComposerSnapshot, started: Instant) -> Result<Self, PrepareError> {
        let alone = !matches!(snapshot.content, SendContent::Album(_));
        let mut files = HashMap::new();
        for attachment in snapshot.content.attachments() {
            if started.elapsed() > PREP_BUDGET {
                return Err(PrepareError::TimedOut);
            }
            if files.contains_key(&attachment.path) {
                continue;
            }
            let file = prepare_file(attachment, snapshot.media, alone)?;
            files.insert(attachment.path.clone(), file);
        }
        Ok(Self { files })
    }

    /// `self` with `file` read from `path` (tests and callers that read a
    /// file some other way).
    pub fn with_file(mut self, path: impl Into<PathBuf>, file: PreparedFile) -> Self {
        self.files.insert(path.into(), file);
        self
    }

    pub fn file(&self, path: &Path) -> Option<&PreparedFile> {
        self.files.get(path)
    }
}

/// A GIF's size and length: from `external` (`ffprobe`), else from the
/// shipped decoder, so a machine without the tool still sends them.
fn animation_size(
    path: &Path,
    external: impl FnOnce(&Path) -> Option<VideoProbe>,
) -> AnimationSize {
    external(path)
        .or_else(|| crate::video::probe_with_decoder(path, false))
        .map(|probe| AnimationSize {
            duration: probe.duration,
            width: probe.width,
            height: probe.height,
        })
        .unwrap_or_default()
}

fn prepare_file(
    attachment: &ComposerAttachment,
    media: MediaSendOptions,
    alone: bool,
) -> Result<PreparedFile, PrepareError> {
    let mut file = PreparedFile::default();
    match attachment.kind {
        AttachmentKind::Photo => {
            file.send_path =
                Some(send_path_scaled(attachment, media)?.ok_or(PrepareError::Unreadable)?);
        }
        AttachmentKind::Video if alone && attachment.extras.is_gif() => {
            file.animation = Some(animation_size(&attachment.path, |path| {
                crate::video::probe_with_ffprobe(path, false)
            }));
            file.thumbnail = crate::video::write_video_thumbnail(&attachment.path, 0);
        }
        AttachmentKind::Video => {
            file.video = Some(
                crate::video::probe_local_video(&attachment.path)
                    .map_err(|_| PrepareError::Video)?,
            );
            file.thumbnail = crate::video::write_video_thumbnail(
                &attachment.path,
                attachment.extras.start_timestamp(),
            );
        }
        AttachmentKind::VideoNote => {
            let probe = crate::video::probe_local_video_note(&attachment.path)
                .map_err(|_| PrepareError::VideoNote)?;
            file.note = Some(PreparedNote {
                probe,
                thumbnail: crate::video::write_video_note_thumbnail(&attachment.path),
            });
        }
        AttachmentKind::Document => {}
    }
    Ok(file)
}

impl ComposerSnapshot {
    /// Some file needs ffprobe or ffmpeg before it can be sent.
    pub fn needs_media_prep(&self) -> bool {
        self.content.attachments().iter().any(|attachment| {
            matches!(
                attachment.kind,
                AttachmentKind::Photo | AttachmentKind::Video | AttachmentKind::VideoNote
            )
        })
    }

    /// Attach the files read in the background.
    pub fn with_prepared(mut self, prepared: PreparedMedia) -> Self {
        self.prepared = Some(std::sync::Arc::new(prepared));
        self
    }

    /// What was read from `path` ahead of the send, if it was.
    pub fn prepared_file(&self, path: &Path) -> Option<&PreparedFile> {
        self.prepared.as_deref()?.file(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{ChatId, ViewGeneration};

    fn attachment(name: &str, kind: AttachmentKind) -> ComposerAttachment {
        ComposerAttachment {
            id: Default::default(),
            path: PathBuf::from(name),
            kind,
            file_name: name.into(),
            spoiler: false,
            extras: Default::default(),
        }
    }

    fn snapshot(attachment: ComposerAttachment) -> ComposerSnapshot {
        ComposerSnapshot::capture_with_attachment(
            ChatId(1),
            ViewGeneration(0),
            "",
            Some(attachment),
        )
    }

    #[test]
    fn only_photos_videos_and_round_videos_need_preparing() {
        for (kind, needs) in [
            (AttachmentKind::Photo, true),
            (AttachmentKind::Video, true),
            (AttachmentKind::VideoNote, true),
            (AttachmentKind::Document, false),
        ] {
            assert_eq!(snapshot(attachment("a", kind)).needs_media_prep(), needs);
        }
        assert!(!ComposerSnapshot::capture(ChatId(1), ViewGeneration(0), "hi").needs_media_prep());
    }

    #[test]
    fn an_unreadable_video_fails_the_prepare_quickly() {
        let snap = snapshot(attachment("/no/such/dir/clip.mp4", AttachmentKind::Video));
        assert_eq!(
            PreparedMedia::prepare(&snap, Instant::now()),
            Err(PrepareError::Video)
        );
    }

    #[test]
    fn an_unreadable_round_video_fails_the_prepare_quickly() {
        let snap = snapshot(attachment(
            "/no/such/dir/note.mp4",
            AttachmentKind::VideoNote,
        ));
        assert_eq!(
            PreparedMedia::prepare(&snap, Instant::now()),
            Err(PrepareError::VideoNote)
        );
    }

    #[test]
    fn a_budget_spent_by_earlier_snapshots_ends_the_prepare() {
        let snap = snapshot(attachment("/x/a.txt", AttachmentKind::Document));
        // A clock younger than the budget cannot show a spent one.
        let Some(started) = Instant::now().checked_sub(PREP_BUDGET + Duration::from_secs(1)) else {
            return;
        };
        assert_eq!(
            PreparedMedia::prepare(&snap, started),
            Err(PrepareError::TimedOut)
        );
    }

    #[test]
    fn a_gif_is_measured_without_ffprobe() {
        if !crate::video_decode::available() {
            return;
        }
        let clip = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip-h264-aac.mp4");
        // As on a machine with no `ffprobe`.
        let size = animation_size(&clip, |_| None);
        assert!(
            size.width > 0 && size.height > 0 && size.duration > 0,
            "{size:?}"
        );
    }

    #[test]
    fn documents_prepare_to_nothing() {
        let snap = snapshot(attachment("/x/a.txt", AttachmentKind::Document));
        let prepared = PreparedMedia::prepare(&snap, Instant::now()).unwrap();
        assert_eq!(
            prepared.file(Path::new("/x/a.txt")),
            Some(&PreparedFile::default())
        );
    }
}
