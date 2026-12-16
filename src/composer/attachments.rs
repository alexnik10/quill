//! Composer attachments: picked, dropped and pasted files.

use super::*;

/// How the user chose to send a local file.
/// Video is `inputMessageVideo`, not a document (tdesktop Photo/Video vs File).
/// A video note is `inputMessageVideoNote` and is not mixed into an album.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachmentKind {
    Photo,
    Document,
    Video,
    VideoNote,
}

/// Which tray entry an attachment is: the same file attached twice is two
/// entries, so a path (or an index that another window can shift) cannot
/// tell them apart. Assigned when the entry joins a tray.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AttachmentId(u64);

impl AttachmentId {
    pub fn fresh() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
    }
}

impl Default for AttachmentId {
    fn default() -> Self {
        Self::fresh()
    }
}

/// A local file the user explicitly attached. Path is canonical at pick time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposerAttachment {
    pub id: AttachmentId,
    pub path: PathBuf,
    pub kind: AttachmentKind,
    pub file_name: String,
    /// Send hidden behind a spoiler (`has_spoiler`; photos and videos).
    pub spoiler: bool,
    /// Cover, GIF and video-editor state (`media_options.rs`).
    pub extras: AttachmentExtras,
}

/// Whether the video file has no sound track (ffprobe). Blocks; a file it
/// can't read counts as having sound, so it stays a video.
pub fn without_sound_track(path: &Path) -> bool {
    crate::video_edit::probe_source(path).is_some_and(|source| !source.has_audio)
}

/// tdesktop `AlbumType`: what may share one album.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AlbumType {
    PhotoVideo,
    File,
    Music,
}

/// An audio file, sent in an album only with other audio files (tdesktop
/// `PreparedFile::Type::Music`).
fn is_audio_path(path: &Path) -> bool {
    let ext = path.extension().and_then(|ext| ext.to_str()).unwrap_or("");
    ["mp3", "m4a", "ogg", "oga", "opus", "flac", "wav", "aac"]
        .iter()
        .any(|audio| ext.eq_ignore_ascii_case(audio))
}

/// The media kind a file is sent as when dropped or pasted, by extension:
/// tdesktop `IsVideoFile` for videos, and for photos the formats its
/// `QImageReader` reads (`CheckForImage`). Anything else is a file. Whether
/// the file really is one is found out when it joins the tray
/// (`send_box_media_check.rs`).
pub fn media_kind_for(path: &Path) -> Option<AttachmentKind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" | "jfif" | "png" | "webp" => Some(AttachmentKind::Photo),
        "mp4" | "mov" | "m4v" | "webm" => Some(AttachmentKind::Video),
        _ if photo_needs_jpeg(path) => Some(AttachmentKind::Photo),
        _ => None,
    }
}

/// [`media_kind_for`] for sends that take the file as it is, with no tray to
/// convert it first (message edits, covers, poll options).
pub fn direct_media_kind_for(path: &Path) -> Option<AttachmentKind> {
    media_kind_for(path).filter(|_| !photo_needs_jpeg(path))
}

/// A picture Telegram takes as a photo only as a JPEG (tdesktop re-encodes
/// every photo, `ComputePhotoJpegBytes`).
pub fn photo_needs_jpeg(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            let ext = ext.to_ascii_lowercase();
            matches!(
                ext.as_str(),
                "heic" | "heif" | "avif" | "jxl" | "bmp" | "tif" | "tiff" | "tga" | "ico"
            )
        })
}

/// tdesktop `ValidateThumbDimensions`: a photo or video with a side more than
/// 20 times the other goes as a file.
pub fn media_dimensions_valid(width: u32, height: u32) -> bool {
    width > 0
        && height > 0
        && u64::from(width) <= 20 * u64::from(height)
        && u64::from(height) <= 20 * u64::from(width)
}

impl ComposerAttachment {
    /// Telegram Desktop's "Send without compression": every attachment
    /// goes as a file (`as_files`), or back to photo/video where the file
    /// is one. All at once, since an album can't mix files and media.
    pub fn set_send_as_files(list: &mut [Self], as_files: bool) {
        for attachment in list {
            let media = media_kind_for(&attachment.path);
            let gif = is_gif_path(&attachment.path);
            match (as_files, media) {
                (true, Some(_)) => {
                    attachment.kind = AttachmentKind::Document;
                    attachment.spoiler = false;
                    attachment.extras.hold_gif();
                }
                (false, Some(kind))
                    if attachment.kind == AttachmentKind::Document
                        && !attachment.extras.file_only() =>
                {
                    attachment.kind = kind;
                    attachment.extras.release_gif();
                }
                (true, None) if gif && attachment.extras.is_gif() => {
                    attachment.kind = AttachmentKind::Document;
                    attachment.extras.hold_gif();
                    attachment.spoiler = false;
                }
                (false, None) if gif && attachment.kind == AttachmentKind::Document => {
                    attachment.kind = AttachmentKind::Video;
                    attachment.extras.set_gif(true);
                }
                _ => {}
            }
        }
    }

    /// Whether the tray can switch between files and compressed media:
    /// some attachment is a photo, video or GIF file.
    pub fn can_send_as_files(list: &[Self]) -> bool {
        list.iter().any(Self::switchable)
    }

    /// A photo, video or GIF file that could go either as media or as a
    /// file. A file kept as a file (`keep_as_file`) cannot.
    fn switchable(&self) -> bool {
        !self.extras.file_only()
            && (media_kind_for(&self.path).is_some() || is_gif_path(&self.path))
    }

    /// Whether the tray is in "Send without compression": it has files
    /// that could go as media and all of those go as files. The one rule
    /// for the checkbox, the next drop and the send options; a file kept
    /// as a file and a plain document do not count either way.
    pub fn sends_as_files(list: &[Self]) -> bool {
        Self::can_send_as_files(list)
            && list
                .iter()
                .filter(|att| att.switchable())
                .all(|att| att.kind == AttachmentKind::Document)
    }

    /// What was read about the file showed it can only go as a file.
    pub fn keep_as_file(&mut self) {
        self.kind = AttachmentKind::Document;
        self.spoiler = false;
        self.extras.set_gif(false);
        self.extras.set_photo(PhotoPrep::FileOnly);
    }

    /// The picture a photo shows and goes out as: the JPEG made for it, or
    /// the file itself.
    pub fn photo_file(&self) -> &Path {
        self.extras.photo_jpeg().unwrap_or(&self.path)
    }

    /// tdesktop `modifications.gif = !hasAudio`: an `.mp4` video may be a
    /// GIF when it has no sound track. This says whether the file is worth
    /// checking with [`without_sound_track`]; the check runs ffprobe, so the
    /// UI does it in the background and then sets `extras.is_gif()`.
    pub fn needs_sound_check(&self) -> bool {
        self.kind == AttachmentKind::Video
            && !self.extras.is_gif()
            && self
                .path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
    }

    /// Whether this attachment goes out as a GIF animation when the tray is
    /// sent: it is a GIF and goes alone (one file, separate messages, or a
    /// video whose sound was taken out, which leaves the album).
    pub fn sends_as_animation(&self, tray_len: usize, grouped: bool) -> bool {
        self.extras.is_gif() && (tray_len == 1 || !grouped || self.extras.sound_removed())
    }

    /// The album this attachment can share (tdesktop `GroupTypeForFile`):
    /// photos and videos, files, or audio files, which TDLib does not mix
    /// with other files. `None` goes alone: a video note, and a video
    /// turned into a GIF.
    fn album_type(&self) -> Option<AlbumType> {
        match self.kind {
            AttachmentKind::VideoNote => None,
            _ if self.extras.sound_removed() => None,
            AttachmentKind::Photo | AttachmentKind::Video => Some(AlbumType::PhotoVideo),
            AttachmentKind::Document if is_audio_path(&self.path) => Some(AlbumType::Music),
            AttachmentKind::Document => Some(AlbumType::File),
        }
    }

    /// Whether `list` is one album: two or more attachments of one album
    /// type.
    pub fn albumable(list: &[Self]) -> bool {
        list.len() >= 2
            && list
                .first()
                .and_then(Self::album_type)
                .is_some_and(|kind| list.iter().all(|att| att.album_type() == Some(kind)))
    }

    /// The messages the tray is sent as, in tray order (tdesktop
    /// `GroupRanges`): a new message starts where the album type changes
    /// or an album reaches [`ALBUM_MAX_ITEMS`](crate::album::ALBUM_MAX_ITEMS),
    /// and an attachment of no album type goes alone. When `grouped` is
    /// false every file is its own message. Each inner list of two or more
    /// is an album.
    pub fn split_for_send(list: &[Self], grouped: bool) -> Vec<Vec<Self>> {
        let mut groups: Vec<Vec<Self>> = Vec::new();
        for att in list {
            let kind = att.album_type().filter(|_| grouped);
            let joins = groups.last().is_some_and(|group| {
                kind.is_some()
                    && group.len() < crate::album::ALBUM_MAX_ITEMS
                    && group.first().and_then(Self::album_type) == kind
            });
            match groups.last_mut() {
                Some(group) if joins => group.push(att.clone()),
                _ => groups.push(vec![att.clone()]),
            }
        }
        groups
    }

    /// Append an explicit OS file drop (or pasted files), preserving the
    /// draft on failure. Like Telegram Desktop, photos and videos stay
    /// media next to other files, and the send splits the tray into one
    /// album per type ([`Self::split_for_send`]); a tray switched to
    /// "send without compression" takes them as files.
    pub fn append_dropped_files(
        list: &mut Vec<Self>,
        paths: &[PathBuf],
    ) -> Result<usize, &'static str> {
        if paths.is_empty() {
            return Ok(0);
        }
        let as_files = Self::sends_as_files(list);
        // A lone `.gif` goes out as a GIF (an animation, with a caption
        // like any media); next to other files it stays a file.
        let gif_alone =
            list.is_empty() && paths.len() == 1 && paths.first().is_some_and(|p| is_gif_path(p));
        let planned: Vec<(PathBuf, AttachmentKind)> = paths
            .iter()
            .map(|path| {
                let kind = if gif_alone {
                    AttachmentKind::Video
                } else {
                    media_kind_for(path)
                        .filter(|_| !as_files)
                        .unwrap_or(AttachmentKind::Document)
                };
                (path.clone(), kind)
            })
            .collect();
        let had_gif = list
            .iter()
            .any(|att| is_gif_path(&att.path) && att.extras.is_gif());
        let added = Self::append_planned(list, &planned)?;
        if gif_alone && let Some(first) = list.first_mut() {
            first.extras.set_gif(true);
        }
        if had_gif {
            // An animated `.gif` file is only sent alone: next to other files it is a file.
            for att in list
                .iter_mut()
                .filter(|att| is_gif_path(&att.path) && att.extras.is_gif())
            {
                att.kind = AttachmentKind::Document;
                att.extras.set_gif(false);
            }
        }
        Ok(added)
    }

    /// Append files whose kind was already chosen, for example by the drop
    /// zone they landed on. All or nothing: on failure the list is unchanged.
    pub fn append_planned(
        list: &mut Vec<Self>,
        planned: &[(PathBuf, AttachmentKind)],
    ) -> Result<usize, &'static str> {
        if planned.is_empty() {
            return Ok(0);
        }
        let picked = planned
            .iter()
            .map(|(path, kind)| Self::pick(path, *kind))
            .collect::<Option<Vec<_>>>()
            .ok_or("Could not attach files. Drop existing files, not folders.")?;

        list.extend(picked);
        Ok(planned.len())
    }

    /// Validate `candidate` as a user-picked send path. Never call with paths
    /// taken from untrusted TDLib JSON.
    pub fn pick(candidate: &Path, kind: AttachmentKind) -> Option<Self> {
        let path = pick_send_path(candidate)?;
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file")
            .to_string();
        Some(Self {
            id: AttachmentId::fresh(),
            path,
            kind,
            file_name,
            spoiler: false,
            extras: AttachmentExtras::default(),
        })
    }

    /// Add a picked file. A document replaces the list (documents are not mixed
    /// into a photo/video album). Photos and videos accumulate.
    pub fn push_attachment(list: &mut Vec<Self>, mut next: Self) {
        next.id = AttachmentId::fresh();
        match next.kind {
            AttachmentKind::Document | AttachmentKind::VideoNote => {
                list.clear();
                list.push(next);
            }
            AttachmentKind::Photo | AttachmentKind::Video => {
                if list
                    .iter()
                    .any(|att| !matches!(att.kind, AttachmentKind::Photo | AttachmentKind::Video))
                {
                    list.clear();
                }
                list.push(next);
            }
        }
    }

    /// Path string safe to embed in `inputFileLocal` (matches the pick).
    pub fn send_path_str(&self) -> Option<String> {
        if !is_explicit_send_path(&self.path, &self.path) {
            return None;
        }
        Some(self.path.to_string_lossy().into_owned())
    }
}

/// Parity slice (platform-paste-image): persist clipboard image bytes in a
/// folder of the app's private work root (`quill-send-photos`, which the
/// startup sweep empties of stale entries and which is removed at exit) and
/// pick the file as a photo attachment. The file is made new, readable by
/// its owner only; the send path is canonicalized at pick time like any
/// user-picked file. Returns `None` when the bytes can't be persisted.
pub fn clipboard_image_attachment(bytes: &[u8], extension: &str) -> Option<ComposerAttachment> {
    use std::io::Write as _;
    // A process-wide counter keeps two pastes apart.
    static PASTE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = PASTE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let folder = crate::scratch::temp_work_dir("quill-send-photos")
        .join(format!("paste-{}-{seq}", std::process::id()));
    crate::local_path::secure_create_dir(&folder).ok()?;
    crate::scratch::remove_at_exit(folder.clone());
    let path = folder.join(format!("quill-paste-{seq}.{extension}"));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(&path).ok()?;
    file.write_all(bytes).ok()?;
    drop(file);
    ComposerAttachment::pick(&path, AttachmentKind::Photo)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::{SystemTime, UNIX_EPOCH};
    use std::fs;

    fn attachment(name: &str, kind: AttachmentKind) -> ComposerAttachment {
        ComposerAttachment {
            id: Default::default(),
            path: PathBuf::from(format!("/tmp/{name}")),
            kind,
            file_name: name.to_string(),
            spoiler: true,
            extras: AttachmentExtras::default(),
        }
    }

    #[test]
    fn media_kinds_follow_tdesktop() {
        for name in [
            "a.jpg", "a.JFIF", "a.png", "a.webp", "a.heic", "a.HEIF", "a.avif", "a.jxl",
        ] {
            assert_eq!(
                media_kind_for(Path::new(name)),
                Some(AttachmentKind::Photo),
                "{name}"
            );
        }
        for name in ["a.mp4", "a.mov", "a.m4v", "a.webm"] {
            assert_eq!(
                media_kind_for(Path::new(name)),
                Some(AttachmentKind::Video),
                "{name}"
            );
        }
        for name in ["a.mkv", "a.avi", "a.dng", "a.psd", "a.pdf", "a.gif"] {
            assert_eq!(media_kind_for(Path::new(name)), None, "{name}");
        }
        assert_eq!(direct_media_kind_for(Path::new("a.heic")), None);
        assert_eq!(
            direct_media_kind_for(Path::new("a.webm")),
            Some(AttachmentKind::Video)
        );
    }

    #[test]
    fn narrow_media_stays_a_file() {
        assert!(media_dimensions_valid(2000, 100));
        assert!(!media_dimensions_valid(2001, 100));
        assert!(!media_dimensions_valid(100, 2001));
        assert!(!media_dimensions_valid(0, 100));
    }

    #[test]
    fn a_file_only_attachment_is_not_offered_compression() {
        let mut list = vec![ComposerAttachment {
            id: Default::default(),
            path: PathBuf::from("/a/moving.webp"),
            kind: AttachmentKind::Photo,
            file_name: "moving.webp".into(),
            spoiler: true,
            extras: Default::default(),
        }];
        assert!(ComposerAttachment::can_send_as_files(&list));
        list[0].keep_as_file();
        assert_eq!(list[0].kind, AttachmentKind::Document);
        assert!(!list[0].spoiler);
        assert!(!ComposerAttachment::can_send_as_files(&list));
        ComposerAttachment::set_send_as_files(&mut list, false);
        assert_eq!(list[0].kind, AttachmentKind::Document);
    }

    #[test]
    fn a_file_kept_as_a_file_does_not_switch_the_tray_to_files() {
        let mut wide = attachment("wide.jpg", AttachmentKind::Photo);
        wide.keep_as_file();
        let mut list = vec![wide, attachment("a.jpg", AttachmentKind::Photo)];
        assert!(
            !ComposerAttachment::sends_as_files(&list),
            "the checkbox and the next drop agree: compressed"
        );
        ComposerAttachment::set_send_as_files(&mut list, true);
        assert!(ComposerAttachment::sends_as_files(&list));
        ComposerAttachment::set_send_as_files(&mut list, false);
        assert!(!ComposerAttachment::sends_as_files(&list));
        assert_eq!(list[0].kind, AttachmentKind::Document, "still a file");
        assert_eq!(list[1].kind, AttachmentKind::Photo);
        let only_file = vec![attachment("b.pdf", AttachmentKind::Document)];
        assert!(!ComposerAttachment::sends_as_files(&only_file));
    }

    #[test]
    fn files_and_media_do_not_share_an_album() {
        let item = |name: &str, kind| ComposerAttachment {
            id: Default::default(),
            path: PathBuf::from(name),
            kind,
            file_name: name.into(),
            spoiler: false,
            extras: Default::default(),
        };
        let list = [
            item("a.jpg", AttachmentKind::Photo),
            item("b.mp4", AttachmentKind::Video),
            item("c.heic", AttachmentKind::Document),
            item("d.jpg", AttachmentKind::Photo),
        ];
        let groups = ComposerAttachment::split_for_send(&list, true);
        let sizes: Vec<usize> = groups.iter().map(Vec::len).collect();
        assert_eq!(sizes, [2, 1, 1]);
    }

    #[test]
    fn send_as_files_switches_media_both_ways_and_drops_spoilers() {
        let mut list = vec![
            attachment("a.jpg", AttachmentKind::Photo),
            attachment("b.mp4", AttachmentKind::Video),
            attachment("notes.txt", AttachmentKind::Document),
        ];
        assert!(ComposerAttachment::can_send_as_files(&list));
        ComposerAttachment::set_send_as_files(&mut list, true);
        assert!(list.iter().all(|a| a.kind == AttachmentKind::Document));
        assert!(!list[0].spoiler);
        ComposerAttachment::set_send_as_files(&mut list, false);
        assert_eq!(list[0].kind, AttachmentKind::Photo);
        assert_eq!(list[1].kind, AttachmentKind::Video);
        assert_eq!(list[2].kind, AttachmentKind::Document);
        assert!(!ComposerAttachment::can_send_as_files(&list[2..]));
    }
    /// Parity slice (platform-paste-image): pasted bytes persist to a temp
    /// file and come back as a Photo attachment with a png suffix.
    #[test]
    fn clipboard_image_attachment_persists_png_bytes() {
        // Minimal 1x1 PNG.
        let bytes: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        let att = clipboard_image_attachment(bytes, "png").expect("persisted");
        assert_eq!(att.kind, AttachmentKind::Photo);
        assert!(att.path.extension().and_then(|e| e.to_str()) == Some("png"));
        assert!(att.path.is_file());
        assert_eq!(fs::read(&att.path).expect("read back"), bytes);
        // In the swept work folder, readable by its owner only.
        assert!(
            att.path.to_string_lossy().contains("quill-send-photos"),
            "{:?}",
            att.path
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(&att.path).expect("meta").permissions().mode();
            assert_eq!(mode & 0o077, 0, "no access for group or others");
        }
        fs::remove_file(&att.path).ok();
    }

    /// Parity slice (platform-paste-image): distinct pastes get distinct temp
    /// files (a folder of their own: sequence + pid), even in the same clock tick.
    #[test]
    fn clipboard_image_attachment_names_are_unique() {
        let bytes: &[u8] = &[0x89, b'P', b'N', b'G'];
        let first = clipboard_image_attachment(bytes, "png").expect("first");
        let second = clipboard_image_attachment(bytes, "png").expect("second");
        assert_ne!(first.path, second.path);
        fs::remove_file(&first.path).ok();
        fs::remove_file(&second.path).ok();
    }

    #[test]
    fn a_lone_gif_is_a_gif_and_loses_that_next_to_other_files() {
        let root = scratch("gif-drop");
        let (gif, photo) = (root.join("fun.gif"), root.join("a.png"));
        for path in [&gif, &photo] {
            fs::write(path, [1]).unwrap();
        }
        let mut list = Vec::new();
        ComposerAttachment::append_dropped_files(&mut list, std::slice::from_ref(&gif)).unwrap();
        assert_eq!(list[0].kind, AttachmentKind::Video);
        assert!(list[0].extras.is_gif());
        // As a file and back.
        assert!(ComposerAttachment::can_send_as_files(&list));
        ComposerAttachment::set_send_as_files(&mut list, true);
        assert_eq!(list[0].kind, AttachmentKind::Document);
        assert!(!list[0].extras.is_gif());
        ComposerAttachment::set_send_as_files(&mut list, false);
        assert_eq!(list[0].kind, AttachmentKind::Video);
        assert!(list[0].extras.is_gif());
        // Another file turns the GIF into a file; the photo stays a photo.
        ComposerAttachment::append_dropped_files(&mut list, std::slice::from_ref(&photo)).unwrap();
        let kinds: Vec<_> = list.iter().map(|att| att.kind).collect();
        assert_eq!(kinds, [AttachmentKind::Document, AttachmentKind::Photo]);
        assert!(list.iter().all(|att| !att.extras.is_gif()));
        // Dropped together with a photo, it is a file too.
        let mut both = Vec::new();
        ComposerAttachment::append_dropped_files(&mut both, &[gif, photo]).unwrap();
        let kinds: Vec<_> = both.iter().map(|att| att.kind).collect();
        assert_eq!(kinds, [AttachmentKind::Document, AttachmentKind::Photo]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_gif_choice_survives_send_without_compression_on_and_off() {
        let mut silent = attachment("a.mp4", AttachmentKind::Video);
        silent.extras.set_gif(true);
        let mut muted = attachment("b.mp4", AttachmentKind::Video);
        muted.extras.gif = GifMode::SoundRemoved;
        let mut list = [silent, muted];
        ComposerAttachment::set_send_as_files(&mut list, true);
        assert!(list.iter().all(|att| att.kind == AttachmentKind::Document));
        assert!(
            list.iter().all(|att| !att.extras.is_gif()),
            "files, not animations"
        );
        assert!(list.iter().all(|att| !att.extras.sound_removed()));
        ComposerAttachment::set_send_as_files(&mut list, false);
        assert!(list.iter().all(|att| att.kind == AttachmentKind::Video));
        assert_eq!(list[0].extras.gif, GifMode::Gif);
        assert_eq!(list[1].extras.gif, GifMode::SoundRemoved);
    }

    #[test]
    fn gif_videos_leave_the_album_only_when_their_sound_was_taken_out() {
        let mut silent = attachment("a.mp4", AttachmentKind::Video);
        silent.extras.set_gif(true);
        let mut muted = attachment("b.mp4", AttachmentKind::Video);
        muted.extras.gif = GifMode::SoundRemoved;
        let photo = attachment("c.jpg", AttachmentKind::Photo);
        let list = [silent.clone(), photo.clone(), muted.clone()];
        let groups = ComposerAttachment::split_for_send(&list, true);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].len(), 2, "a soundless video stays in the album");
        assert_eq!(groups[1], [muted.clone()]);
        // In tray order: the GIF between two photos splits them.
        let between = [photo.clone(), muted.clone(), photo.clone()];
        let sizes: Vec<usize> = ComposerAttachment::split_for_send(&between, true)
            .iter()
            .map(Vec::len)
            .collect();
        assert_eq!(sizes, [1, 1, 1]);
        // Ungrouped: one message each.
        assert_eq!(ComposerAttachment::split_for_send(&list, false).len(), 3);
        assert!(silent.sends_as_animation(1, true));
        assert!(!silent.sends_as_animation(3, true));
        assert!(silent.sends_as_animation(3, false));
        assert!(muted.sends_as_animation(3, true));
        assert!(!photo.sends_as_animation(1, true));
    }

    #[test]
    fn a_drop_of_23_media_files_goes_out_as_albums_of_10_10_and_3() {
        let root = scratch("many");
        let paths: Vec<PathBuf> = (0..23)
            .map(|ix| {
                let path = root.join(if ix % 3 == 0 {
                    format!("{ix:02}.mp4")
                } else {
                    format!("{ix:02}.jpg")
                });
                fs::write(&path, b"x").unwrap();
                path
            })
            .collect();
        let mut list = Vec::new();
        assert_eq!(
            ComposerAttachment::append_dropped_files(&mut list, &paths),
            Ok(23)
        );
        let groups = ComposerAttachment::split_for_send(&list, true);
        let sizes: Vec<usize> = groups.iter().map(Vec::len).collect();
        assert_eq!(sizes, [10, 10, 3]);
        let order: Vec<&str> = groups
            .iter()
            .flatten()
            .map(|att| att.file_name.as_str())
            .collect();
        let dropped: Vec<&str> = list.iter().map(|att| att.file_name.as_str()).collect();
        assert_eq!(order, dropped);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn twelve_files_go_as_albums_of_10_and_2_and_never_with_media() {
        let files: Vec<ComposerAttachment> = (0..12)
            .map(|ix| attachment(&format!("{ix:02}.txt"), AttachmentKind::Document))
            .collect();
        assert!(ComposerAttachment::albumable(&files));
        let sizes: Vec<usize> = ComposerAttachment::split_for_send(&files, true)
            .iter()
            .map(Vec::len)
            .collect();
        assert_eq!(sizes, [10, 2]);
        let mut mixed = files[..2].to_vec();
        mixed.push(attachment("c.jpg", AttachmentKind::Photo));
        assert!(!ComposerAttachment::albumable(&mixed));
        assert!(!ComposerAttachment::albumable(&files[..1]));
    }

    #[test]
    fn a_mixed_tray_goes_as_one_message_per_album_type_in_order() {
        let names = |groups: Vec<Vec<ComposerAttachment>>| -> Vec<Vec<String>> {
            groups
                .into_iter()
                .map(|group| group.into_iter().map(|att| att.file_name).collect())
                .collect()
        };
        let photo = |name: &str| attachment(name, AttachmentKind::Photo);
        let file = |name: &str| attachment(name, AttachmentKind::Document);
        let tray = [photo("a.jpg"), photo("b.jpg"), file("c.txt")];
        assert_eq!(
            names(ComposerAttachment::split_for_send(&tray, true)),
            [vec!["a.jpg", "b.jpg"], vec!["c.txt"]]
        );
        // Audio files are their own album type: TDLib does not group them
        // with other files.
        let tray = [file("a.mp3"), file("b.mp3"), file("c.txt"), file("d.pdf")];
        assert_eq!(
            names(ComposerAttachment::split_for_send(&tray, true)),
            [vec!["a.mp3", "b.mp3"], vec!["c.txt", "d.pdf"]]
        );
        assert!(!ComposerAttachment::albumable(&tray[1..3]));
        assert_eq!(ComposerAttachment::split_for_send(&tray, false).len(), 4);
    }

    #[test]
    fn an_mp4_without_a_sound_track_is_marked_as_a_gif() {
        let root = scratch("silent-gif");
        let make = |name: &str, with_sound: bool| {
            let path = root.join(name);
            let mut args = vec![
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=1:size=64x64:rate=5",
            ];
            if with_sound {
                args.extend(["-f", "lavfi", "-i", "sine=duration=1", "-c:a", "aac"]);
            }
            args.extend(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-shortest"]);
            let mut args: Vec<String> = args.into_iter().map(String::from).collect();
            args.push(path.to_string_lossy().into_owned());
            let made =
                crate::video_encoder::h264_job("The test clip", &args, 64 * 64).is_ok_and(|job| {
                    let mut command = crate::video_encoder::quiet_command_for(&job.program);
                    command.args(&job.args);
                    crate::child_timeout::output_within(
                        &mut command,
                        crate::child_timeout::transcode_limit(1.0),
                    )
                    .is_ok_and(|out| out.status.success())
                });
            made.then_some(path)
        };
        // Skipped where ffmpeg isn't installed.
        let (Some(silent), Some(loud)) = (make("silent.mp4", false), make("loud.mp4", true)) else {
            return;
        };
        assert!(without_sound_track(&silent), "no sound track: a GIF");
        assert!(!without_sound_track(&loud), "with sound: a video");
        assert!(!without_sound_track(&root.join("missing.mp4")));
        let mut att = ComposerAttachment::pick(&silent, AttachmentKind::Video).unwrap();
        assert!(att.needs_sound_check());
        att.extras.set_gif(true);
        assert!(!att.needs_sound_check());
        let photo = ComposerAttachment::pick(&loud, AttachmentKind::Photo).unwrap();
        assert!(!photo.needs_sound_check());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_gif_video_stays_gif_when_more_files_are_added() {
        let root = scratch("gif-keeps");
        let (clip, photo) = (root.join("a.mp4"), root.join("b.png"));
        for path in [&clip, &photo] {
            fs::write(path, [1]).unwrap();
        }
        let mut list = Vec::new();
        ComposerAttachment::append_dropped_files(&mut list, std::slice::from_ref(&clip)).unwrap();
        list[0].extras.gif = GifMode::SoundRemoved;
        ComposerAttachment::append_dropped_files(&mut list, std::slice::from_ref(&photo)).unwrap();
        assert_eq!(list.len(), 2);
        assert!(list[0].extras.sound_removed());
        assert_eq!(list[0].kind, AttachmentKind::Video);
        let _ = fs::remove_dir_all(&root);
    }

    fn scratch(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "quill-composer-{}-{}-{}",
            label,
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn attachment_pick_and_caption_only_send() {
        let root = scratch("attach");
        let photo = root.join("shot.png");
        fs::write(&photo, [9, 9]).unwrap();
        let att = ComposerAttachment::pick(&photo, AttachmentKind::Photo).unwrap();
        assert_eq!(att.file_name, "shot.png");
        assert!(att.send_path_str().is_some());
        let empty_text = ComposerSnapshot::capture_with_attachment(
            ChatId(1),
            ViewGeneration(1),
            "   ",
            Some(att.clone()),
        );
        assert!(!empty_text.is_empty());
        assert_eq!(empty_text.caption(), "");
        assert!(
            ComposerAttachment::pick(&root.join("nope.png"), AttachmentKind::Document).is_none()
        );
        let note = root.join("round.mp4");
        fs::write(&note, [1]).unwrap();
        let video_note = ComposerAttachment::pick(&note, AttachmentKind::VideoNote).unwrap();
        let mut list = vec![att];
        ComposerAttachment::push_attachment(&mut list, video_note);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].kind, AttachmentKind::VideoNote);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn dropped_photos_and_videos_stay_media_next_to_files() {
        let root = scratch("media-drop");
        let (photo, clip, doc) = (root.join("a.JPG"), root.join("b.mov"), root.join("c.pdf"));
        for path in [&photo, &clip, &doc] {
            fs::write(path, [1]).unwrap();
        }
        let mut list = Vec::new();
        ComposerAttachment::append_dropped_files(&mut list, &[photo.clone(), clip.clone()])
            .unwrap();
        let kinds: Vec<_> = list.iter().map(|att| att.kind).collect();
        assert_eq!(kinds, [AttachmentKind::Photo, AttachmentKind::Video]);
        let mut mixed = Vec::new();
        ComposerAttachment::append_dropped_files(&mut mixed, &[photo.clone(), doc.clone()])
            .unwrap();
        let kinds: Vec<_> = mixed.iter().map(|att| att.kind).collect();
        assert_eq!(kinds, [AttachmentKind::Photo, AttachmentKind::Document]);
        // A tray sent without compression takes a new picture as a file.
        ComposerAttachment::set_send_as_files(&mut mixed, true);
        ComposerAttachment::append_dropped_files(&mut mixed, &[clip]).unwrap();
        assert!(mixed.iter().all(|att| att.kind == AttachmentKind::Document));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn dropped_files_append_atomically_and_keep_every_file() {
        let root = scratch("file-drop");
        let photo = root.join("draft.png");
        let file = root.join("notes.txt");
        fs::write(&photo, [1]).unwrap();
        fs::write(&file, b"notes").unwrap();
        let mut list = vec![ComposerAttachment::pick(&photo, AttachmentKind::Photo).unwrap()];
        assert_eq!(
            ComposerAttachment::append_dropped_files(&mut list, &[]),
            Ok(0)
        );
        let before = list.clone();
        for invalid in [root.clone(), root.join("missing.txt")] {
            assert!(
                ComposerAttachment::append_dropped_files(&mut list, &[file.clone(), invalid])
                    .is_err()
            );
            assert_eq!(list, before);
        }
        assert_eq!(
            ComposerAttachment::append_dropped_files(&mut list, &[file.clone(), photo.clone()]),
            Ok(2)
        );
        assert_eq!(list.len(), 3);
        assert_eq!(list[0], before[0]);
        assert!(list[1..].iter().all(|att| att.send_path_str().is_some()));
        assert_eq!(list[1].kind, AttachmentKind::Document);
        assert_eq!(list[2].kind, AttachmentKind::Photo);
        assert_eq!(list[1].path, fs::canonicalize(file).unwrap());
        assert_eq!(list[2].path, fs::canonicalize(photo).unwrap());
        fs::remove_dir_all(root).unwrap();
    }
}
