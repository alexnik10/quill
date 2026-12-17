use super::*;
use crate::ids::FileId;
use crate::text::TextEntity;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;

/// `photo` + caption flags from `messagePhoto` (TDLib 1.8.67).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhotoContent {
    pub caption: String,
    /// Phase 4.1: entities for `caption` (same list as message text).
    pub caption_entities: Vec<TextEntity>,
    /// MED4: `messagePhoto.show_caption_above_media` (schema:6117).
    pub show_caption_above_media: bool,
    pub sizes: Vec<PhotoSizeView>,
    pub is_secret: bool,
    pub has_spoiler: bool,
    /// `photo.has_stickers`: stickers were added to the photo
    /// (`getAttachedStickerSets` lists them).
    pub has_stickers: bool,
    /// `photo.minithumbnail`: a tiny inline JPEG shown (scaled up, so
    /// soft) until a real size downloads. Never shown for secret or
    /// spoiler photos.
    pub minithumbnail: Option<MiniThumbnail>,
}

impl PhotoContent {
    /// Prefer `photoSize.type == "m"` (box 320), else the largest size ≤ 320px wide.
    pub fn thumb_size(&self) -> Option<&PhotoSizeView> {
        self.sizes
            .iter()
            .find(|size| size.type_name == "m")
            .or_else(|| {
                self.sizes
                    .iter()
                    .filter(|size| size.width > 0 && size.width <= 320)
                    .max_by_key(|size| size.width)
            })
            .or_else(|| {
                self.sizes
                    .iter()
                    .min_by_key(|size| (size.width, size.height))
            })
    }

    pub fn largest_size(&self) -> Option<&PhotoSizeView> {
        self.sizes
            .iter()
            .max_by_key(|size| i64::from(size.width) * i64::from(size.height))
    }

    /// The size an OS notification shows: `"x"` (box 800), else the
    /// thumbnail. Windows toasts take images up to 1024px a side, and a
    /// small file posts quickly, so the original is never used.
    pub fn notification_size(&self) -> Option<&PhotoSizeView> {
        self.sizes
            .iter()
            .find(|size| size.type_name == "x")
            .or_else(|| self.thumb_size())
    }

    pub fn open_file_id(&self) -> Option<FileId> {
        self.largest_size()
            .or_else(|| self.thumb_size())
            .map(|size| size.file_id)
    }

    /// Secret photos must not download on placeholder click (schema: show only while tapped).
    pub fn click_requests_download(&self) -> bool {
        !self.is_secret
    }

    /// Placeholder copy follows file state for secret and spoiler photos.
    pub fn placeholder_label(&self, downloading: bool, ready: bool) -> String {
        let kind = if self.is_secret {
            "Secret photo"
        } else if self.has_spoiler {
            "Photo (spoiler)"
        } else {
            "Photo"
        };
        let state = if ready {
            "ready"
        } else if downloading {
            "downloading…"
        } else {
            "not downloaded"
        };
        format!("{kind} — {state}")
    }
}

/// `photoSize` fields used for display / download (schema: type, photo, width, height).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhotoSizeView {
    pub type_name: String,
    pub width: i32,
    pub height: i32,
    pub file_id: FileId,
}

/// `document` + caption from `messageDocument`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentContent {
    pub file_name: String,
    pub mime_type: String,
    pub caption: String,
    /// Phase 4.1: entities for `caption` (same list as message text).
    pub caption_entities: Vec<TextEntity>,
    pub file_id: FileId,
    /// `document.thumbnail` when it is a picture (JPEG, PNG or WebP): the
    /// row draws it as tdesktop's thumbed file layout. `None` for the
    /// other thumbnail formats and documents without one.
    pub thumbnail: Option<AlbumCoverThumb>,
    /// `document.minithumbnail`: blurred stand-in until the thumbnail lands.
    pub minithumbnail: Option<MiniThumbnail>,
    /// The file's size in bytes when the message arrived (0 if unknown).
    pub size: i64,
}

/// `minithumbnail` (TDLib 1.8.67): JPEG bytes, usually ≤ 40px.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MiniThumbnail {
    pub width: i32,
    pub height: i32,
    /// Raw JPEG from `minithumbnail.data` (`bytes`), shared so a view can
    /// hold it without copying.
    pub data: std::sync::Arc<[u8]>,
}

/// One `thumbnail` used as an album cover (`album_cover_thumbnail` or
/// `external_album_covers`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumCoverThumb {
    pub width: i32,
    pub height: i32,
    pub file_id: FileId,
}

/// Typed `file` + `localFile` + `remoteFile.unique_id` (no `remoteFile.id`
/// — that can be an HTTP URL).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedFile {
    pub id: FileId,
    pub size: i64,
    pub expected_size: i64,
    pub remote_unique_id: String,
    pub local: LocalFileState,
}

impl ParsedFile {
    pub fn usable_path(&self) -> Option<&str> {
        if self.local.is_downloading_completed() && !self.local.path().is_empty() {
            Some(self.local.path())
        } else {
            None
        }
    }

    pub fn needs_download(&self) -> bool {
        self.usable_path().is_none() && self.local.can_be_downloaded()
    }

    /// Download progress fraction from `local.downloaded_size` over the
    /// known total (TGX `TD.getFileProgress` semantics: `downloadedSize /
    /// expectedSize`). `None` when the total is unknown — no percent to show.
    pub fn download_progress(&self) -> Option<f32> {
        let total = self.display_size();
        if total <= 0 {
            return None;
        }
        Some((self.local.downloaded_size() as f32 / total as f32).clamp(0.0, 1.0))
    }

    /// How much of a file being sent the server has, 0 to 1. `None` when
    /// the file is not being sent or its size is unknown.
    pub fn upload_progress(&self) -> Option<f32> {
        let uploaded = self.local.uploaded_size()?;
        let total = self.display_size();
        (total > 0).then(|| (uploaded as f32 / total as f32).clamp(0.0, 1.0))
    }

    pub fn display_size(&self) -> i64 {
        if self.size > 0 {
            self.size
        } else {
            self.expected_size
        }
    }

    pub fn download_left(&self) -> u64 {
        let left = self
            .display_size()
            .saturating_sub(self.local.downloaded_size());
        u64::try_from(left).unwrap_or(0)
    }
}

/// Where a file's local copy stands (`file.local`, `remoteFile`). One value
/// instead of a path with two download flags beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalFileState {
    /// Nothing on disk; `can_download` says TDLib could fetch it.
    Absent { can_download: bool },
    /// Some of it is on disk and no download runs.
    Partial {
        path: String,
        can_download: bool,
        downloaded_size: i64,
        download_offset: i64,
        downloaded_prefix_size: i64,
    },
    /// A download runs.
    Downloading {
        path: String,
        can_download: bool,
        downloaded_size: i64,
        download_offset: i64,
        downloaded_prefix_size: i64,
    },
    /// Fully on disk and readable.
    Complete {
        path: String,
        can_download: bool,
        downloaded_size: i64,
    },
    /// The file is being sent (`remoteFile.is_uploading_active`). It keeps
    /// the local state it was in, whatever that was: sending says nothing
    /// about how much is on disk. `uploaded_size` is how much of it the
    /// server has (`remoteFile.uploaded_size`).
    Uploading {
        local: Box<LocalFileState>,
        uploaded_size: i64,
    },
}

impl Default for LocalFileState {
    fn default() -> Self {
        Self::Absent {
            can_download: false,
        }
    }
}

impl LocalFileState {
    /// The state `file.local` describes. `downloaded_size` is the total
    /// downloaded bytes (schema: "can be used only for calculating download
    /// progress"); `downloaded_prefix_size` is the contiguous readable
    /// prefix, which progress does not use.
    pub fn from_parts(
        path: impl Into<String>,
        can_be_downloaded: bool,
        is_downloading_active: bool,
        is_downloading_completed: bool,
        downloaded_size: i64,
    ) -> Self {
        let path = path.into();
        if is_downloading_completed {
            Self::Complete {
                path,
                can_download: can_be_downloaded,
                downloaded_size,
            }
        } else if is_downloading_active {
            Self::Downloading {
                path,
                can_download: can_be_downloaded,
                downloaded_size,
                download_offset: 0,
                downloaded_prefix_size: 0,
            }
        } else if path.is_empty() && downloaded_size == 0 {
            Self::Absent {
                can_download: can_be_downloaded,
            }
        } else {
            Self::Partial {
                path,
                can_download: can_be_downloaded,
                downloaded_size,
                download_offset: 0,
                downloaded_prefix_size: 0,
            }
        }
    }

    /// Attach TDLib's `download_offset` and `downloaded_prefix_size` to a
    /// partial or downloading local file state.
    pub fn with_prefix(self, download_offset: i64, downloaded_prefix_size: i64) -> Self {
        match self {
            Self::Partial {
                path,
                can_download,
                downloaded_size,
                ..
            } => Self::Partial {
                path,
                can_download,
                downloaded_size,
                download_offset,
                downloaded_prefix_size,
            },
            Self::Downloading {
                path,
                can_download,
                downloaded_size,
                ..
            } => Self::Downloading {
                path,
                can_download,
                downloaded_size,
                download_offset,
                downloaded_prefix_size,
            },
            other => other,
        }
    }

    /// The file is on its way out with `uploaded_size` bytes sent; its
    /// local state stays what it was.
    pub fn into_uploading(self, uploaded_size: i64) -> Self {
        match self {
            Self::Uploading { local, .. } => Self::Uploading {
                local,
                uploaded_size,
            },
            other => Self::Uploading {
                local: Box::new(other),
                uploaded_size,
            },
        }
    }

    /// Bytes the server has of a file being sent; `None` when none is.
    pub fn uploaded_size(&self) -> Option<i64> {
        match self {
            Self::Uploading { uploaded_size, .. } => Some(*uploaded_size),
            _ => None,
        }
    }

    /// The local state, whether or not the file is being sent.
    fn local(&self) -> &Self {
        match self {
            Self::Uploading { local, .. } => local.local(),
            other => other,
        }
    }

    pub fn path(&self) -> &str {
        match self.local() {
            Self::Partial { path, .. }
            | Self::Downloading { path, .. }
            | Self::Complete { path, .. } => path,
            Self::Absent { .. } | Self::Uploading { .. } => "",
        }
    }

    pub fn can_be_downloaded(&self) -> bool {
        match self.local() {
            Self::Absent { can_download }
            | Self::Partial { can_download, .. }
            | Self::Downloading { can_download, .. }
            | Self::Complete { can_download, .. } => *can_download,
            Self::Uploading { .. } => false,
        }
    }

    pub fn is_downloading_active(&self) -> bool {
        matches!(self.local(), Self::Downloading { .. })
    }

    /// Fully on disk.
    pub fn is_downloading_completed(&self) -> bool {
        matches!(self.local(), Self::Complete { .. })
    }

    pub fn is_uploading(&self) -> bool {
        matches!(self, Self::Uploading { .. })
    }

    /// Total downloaded bytes so far.
    pub fn downloaded_size(&self) -> i64 {
        match self.local() {
            Self::Partial {
                downloaded_size, ..
            }
            | Self::Downloading {
                downloaded_size, ..
            }
            | Self::Complete {
                downloaded_size, ..
            } => *downloaded_size,
            Self::Absent { .. } | Self::Uploading { .. } => 0,
        }
    }

    /// Byte offset from which the current/last partial download started.
    pub fn download_offset(&self) -> i64 {
        match self.local() {
            Self::Partial {
                download_offset, ..
            }
            | Self::Downloading {
                download_offset, ..
            } => *download_offset,
            Self::Complete { .. } | Self::Absent { .. } | Self::Uploading { .. } => 0,
        }
    }

    /// Contiguous readable bytes starting at [`Self::download_offset`].
    pub fn downloaded_prefix_size(&self) -> i64 {
        match self.local() {
            Self::Partial {
                downloaded_prefix_size,
                ..
            }
            | Self::Downloading {
                downloaded_prefix_size,
                ..
            } => *downloaded_prefix_size,
            Self::Complete {
                downloaded_size, ..
            } => *downloaded_size,
            Self::Absent { .. } | Self::Uploading { .. } => 0,
        }
    }

    /// Download is neither in flight nor finished (`file` / `updateFile` idle).
    pub fn is_idle_incomplete(&self) -> bool {
        matches!(self.local(), Self::Absent { .. } | Self::Partial { .. })
    }
}

pub(crate) fn parse_message_photo(value: &Value) -> (MessageContent, Vec<ParsedFile>) {
    let photo = value.get("photo");
    let (sizes, files) = photo.map(parse_photo_sizes).unwrap_or_default();
    let (caption, caption_entities) = parse_caption(value.get("caption"));
    (
        MessageContent::Photo(PhotoContent {
            has_stickers: photo
                .and_then(|photo| photo.get("has_stickers"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
            caption,
            caption_entities,
            show_caption_above_media: value
                .get("show_caption_above_media")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            sizes,
            is_secret: value
                .get("is_secret")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            has_spoiler: value
                .get("has_spoiler")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            minithumbnail: photo.and_then(|photo| parse_minithumbnail(photo.get("minithumbnail"))),
        }),
        files,
    )
}

pub(crate) fn parse_message_document(value: &Value) -> (MessageContent, Vec<ParsedFile>) {
    let document = value.get("document");
    let mut files = Vec::new();
    let mut size = 0;
    let file_id = match document.and_then(|d| parse_file(d.get("document")).ok()) {
        Some(file) => {
            let id = file.id;
            size = file.display_size();
            files.push(file);
            id
        }
        None => FileId(0),
    };
    let thumb_value = document.and_then(|d| d.get("thumbnail"));
    let picture_thumb = thumb_value
        .and_then(|thumb| thumb.get("format"))
        .and_then(|format| format.get("@type"))
        .and_then(Value::as_str)
        .is_some_and(|format| {
            matches!(
                format,
                "thumbnailFormatJpeg" | "thumbnailFormatPng" | "thumbnailFormatWebp"
            )
        });
    let thumbnail = match thumb_value {
        Some(thumb) if picture_thumb => parse_album_cover_thumb(thumb, &mut files),
        Some(thumb) => {
            if let Ok(thumb_file) = parse_file(thumb.get("file")) {
                files.push(thumb_file);
            }
            None
        }
        None => None,
    };
    let (caption, caption_entities) = parse_caption(value.get("caption"));
    (
        MessageContent::Document(DocumentContent {
            thumbnail,
            minithumbnail: document.and_then(|d| parse_minithumbnail(d.get("minithumbnail"))),
            file_name: document
                .and_then(|d| d.get("file_name"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            mime_type: document
                .and_then(|d| d.get("mime_type"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            caption,
            caption_entities,
            file_id,
            size,
        }),
        files,
    )
}

pub(crate) fn parse_minithumbnail(value: Option<&Value>) -> Option<MiniThumbnail> {
    let value = value.filter(|value| !value.is_null())?;
    if value.get("@type").and_then(Value::as_str) != Some("minithumbnail") {
        return None;
    }
    let data = parse_tdlib_bytes(value.get("data"));
    if data.is_empty() {
        return None;
    }
    Some(MiniThumbnail {
        width: int53_or_zero(value.get("width")).sat_i32(),
        height: int53_or_zero(value.get("height")).sat_i32(),
        data: data.into(),
    })
}

pub(crate) fn parse_album_cover_thumb(
    value: &Value,
    files: &mut Vec<ParsedFile>,
) -> Option<AlbumCoverThumb> {
    if value.get("@type").and_then(Value::as_str) != Some("thumbnail") {
        return None;
    }
    let file = parse_file(value.get("file")).ok()?;
    if file.id.0 == 0 {
        return None;
    }
    let cover = AlbumCoverThumb {
        width: int53_or_zero(value.get("width")).sat_i32(),
        height: int53_or_zero(value.get("height")).sat_i32(),
        file_id: file.id,
    };
    files.push(file);
    Some(cover)
}

/// TDLib JSON `bytes` is a base64 string (empty when the waveform is unknown).
pub(crate) fn parse_tdlib_bytes(value: Option<&Value>) -> Vec<u8> {
    let Some(text) = value.and_then(Value::as_str) else {
        return Vec::new();
    };
    if text.is_empty() {
        return Vec::new();
    }
    STANDARD.decode(text).unwrap_or_default()
}

/// Parity slice: the `small` file from a `chatPhotoInfo` (`chat.photo` /
/// `updateChatPhoto.photo`, schema 1.8.67, lines 762 and 10488). The small
/// variant is the cheap thumbnail the chat list renders; `big` is not
/// kept. Null/absent/malformed → `None`.
pub(crate) fn parse_chat_photo_small(value: Option<&Value>) -> Option<ParsedFile> {
    let photo = value.filter(|v| !v.is_null())?;
    parse_file(photo.get("small")).ok()
}

pub(crate) fn parse_photo_sizes(photo: &Value) -> (Vec<PhotoSizeView>, Vec<ParsedFile>) {
    let mut files = Vec::new();
    let mut sizes = Vec::new();
    if let Some(entries) = photo.get("sizes").and_then(Value::as_array) {
        for entry in entries {
            let Ok(file) = parse_file(entry.get("photo")) else {
                continue;
            };
            sizes.push(PhotoSizeView {
                type_name: entry
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                width: int53_or_zero(entry.get("width")).sat_i32(),
                height: int53_or_zero(entry.get("height")).sat_i32(),
                file_id: file.id,
            });
            files.push(file);
        }
    }
    (sizes, files)
}

pub(crate) fn parse_file(value: Option<&Value>) -> Result<ParsedFile, ParseError> {
    let value = value.ok_or(ParseError::MissingField)?;
    let id = i32::try_from(int53(value.get("id"))?).map_err(|_| ParseError::BadInt)?;
    let local = value.get("local");
    Ok(ParsedFile {
        id: FileId(id),
        size: int53_or_zero(value.get("size")),
        expected_size: int53_or_zero(value.get("expected_size")),
        remote_unique_id: value
            .get("remote")
            .and_then(|r| r.get("unique_id"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        local: {
            let state = LocalFileState::from_parts(
                local
                    .and_then(|l| l.get("path"))
                    .and_then(Value::as_str)
                    .unwrap_or(""),
                local
                    .and_then(|l| l.get("can_be_downloaded"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                local
                    .and_then(|l| l.get("is_downloading_active"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                local
                    .and_then(|l| l.get("is_downloading_completed"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                int53_or_zero(local.and_then(|l| l.get("downloaded_size"))),
            )
            .with_prefix(
                int53_or_zero(local.and_then(|l| l.get("download_offset"))),
                int53_or_zero(local.and_then(|l| l.get("downloaded_prefix_size"))),
            );
            let uploading = value
                .get("remote")
                .and_then(|remote| remote.get("is_uploading_active"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if uploading {
                let uploaded = int53_or_zero(
                    value
                        .get("remote")
                        .and_then(|remote| remote.get("uploaded_size")),
                );
                state.into_uploading(uploaded)
            } else {
                state
            }
        },
    })
}
