//! Media preview extraction, thumbnail/inline-preview rendering, and text
//! clamping helpers shared by Collapsed and Expanded Newsfeed cards.
#![deny(clippy::indexing_slicing)]

use super::super::image_budget::{Fit, sized_media};
use super::super::mini_image::mini_image;
use super::events::media_type_of;
use gpui_kit::assets::IconName;
use gpui_kit::component::*;
use gpui_kit::*;
use quill::ids::FileId;
use quill::lang::{keys, tr_with};
use quill::local_path::sandboxed_display_path;
use quill::state::Session;
use quill::telegram::envelope::{
    MessageContent, MiniThumbnail, ParsedMessage, PhotoContent, PhotoSizeView, SponsoredMessage,
    format_duration,
};
use quill::telegram::requests::NewsfeedMediaType;
use quill::text::TextEntity;
use std::path::PathBuf;
use unicode_segmentation::UnicodeSegmentation;

/// Maximum character budget for Collapsed snippets when a media thumbnail sits
/// on the right (matches tdesktop's 2-line preview cap).
const COLLAPSED_CHARS_WITH_MEDIA: usize = 136;
/// Maximum character budget for Collapsed snippets without media (3-line cap).
const COLLAPSED_CHARS_TEXT_ONLY: usize = 200;
/// Maximum visible lines before Expanded view shows a "Show more" cutoff
/// (matches tdesktop's `kExpandedMaxLines = 10`).
pub(super) const EXPANDED_MAX_LINES: usize = 10;
/// Maximum visible characters before Expanded view shows a "Show more" cutoff.
pub(super) const EXPANDED_MAX_CHARS: usize = 520;

/// Extracted visual metadata for one media item in a Newsfeed post or ad.
#[derive(Debug, Clone)]
pub(super) struct MediaPreview {
    pub file_type: NewsfeedMediaType,
    pub path: Option<PathBuf>,
    pub minithumbnail: Option<MiniThumbnail>,
    pub dims: Option<(i32, i32)>,
    pub duration_secs: Option<i32>,
    pub icon: IconName,
    pub label: String,
    pub is_spoiler: bool,
}

/// Target width for Expanded inline photo previews (frames are capped at
/// ~640x280); pick the smallest variant that meets this width to save
/// bandwidth instead of downloading multi-megapixel originals.
const EXPANDED_PHOTO_TARGET_WIDTH: i32 = 640;

/// Selects the best photo variant for the active Newsfeed density:
/// - Expanded (`prefer_large = true`): smallest size with `width >= 640`,
///   falling back to the largest available size if none reaches 640px.
/// - Collapsed (`prefer_large = false`): thumbnail size (`type == "m"` or <= 320px).
pub(super) fn select_photo_size(
    photo: &PhotoContent,
    prefer_large: bool,
) -> Option<&PhotoSizeView> {
    if prefer_large {
        photo
            .sizes
            .iter()
            .filter(|s| s.width >= EXPANDED_PHOTO_TARGET_WIDTH)
            .min_by_key(|s| (s.width, s.height))
            .or_else(|| {
                photo
                    .sizes
                    .iter()
                    .max_by_key(|s| (s.width.max(0) as i64) * (s.height.max(0) as i64))
            })
    } else {
        photo.thumb_size().or_else(|| photo.sizes.first())
    }
}

/// Resolves a local photo file from a `PhotoContent` (preferring an expanded
/// preview size when `prefer_large` is true, or thumbnail sizes when false).
pub(super) fn resolve_photo_path(
    photo: &PhotoContent,
    session: Option<&Session>,
    media_roots: &[PathBuf],
    prefer_large: bool,
) -> (Option<PathBuf>, Option<(i32, i32)>) {
    let preferred = select_photo_size(photo, prefer_large);
    let dims = preferred
        .filter(|s| s.width > 0 && s.height > 0)
        .map(|s| (s.width, s.height));

    let resolve_id = |fid: FileId| -> Option<PathBuf> {
        session
            .and_then(|s| s.media.files.get(&fid.0))
            .and_then(|f| sandboxed_display_path(f.local.path(), media_roots))
    };

    if let Some(size) = preferred
        && let Some(path) = resolve_id(size.file_id)
    {
        return (Some(path), dims);
    }
    // Fall back to any downloaded size in the photo.
    for size in photo.sizes.iter().rev() {
        if let Some(path) = resolve_id(size.file_id) {
            let size_dims =
                (size.width > 0 && size.height > 0).then_some((size.width, size.height));
            return (Some(path), size_dims.or(dims));
        }
    }
    (None, dims)
}

fn resolve_file_id(
    file_id: Option<FileId>,
    session: Option<&Session>,
    media_roots: &[PathBuf],
) -> Option<PathBuf> {
    let fid = file_id?;
    session
        .and_then(|s| s.media.files.get(&fid.0))
        .and_then(|f| sandboxed_display_path(f.local.path(), media_roots))
}

/// Returns true when `file_id` should be requested via `download_file`:
/// non-zero, not already on disk, not actively downloading, and downloadable.
fn file_needs_download(session: &Session, file_id: FileId, media_roots: &[PathBuf]) -> bool {
    if file_id.0 == 0 {
        return false;
    }
    match session.media.files.get(&file_id.0) {
        Some(file) => {
            if sandboxed_display_path(file.local.path(), media_roots).is_some() {
                return false;
            }
            !file.local.is_downloading_active()
                && !file.local.is_downloading_completed()
                && file.local.can_be_downloaded()
        }
        None => true,
    }
}

/// Picks the preferred photo `FileId` to download when a photo is not yet local.
fn preferred_photo_file_id(photo: &PhotoContent, prefer_large: bool) -> Option<FileId> {
    select_photo_size(photo, prefer_large)
        .map(|s| s.file_id)
        .filter(|id| id.0 != 0)
}

/// Extracts the primary uncached thumbnail/photo `FileId` for one `MessageContent`.
fn content_download_file_id(
    content: &MessageContent,
    session: &Session,
    media_roots: &[PathBuf],
    prefer_large: bool,
) -> Option<FileId> {
    let candidate = match content {
        MessageContent::Photo(photo) => {
            if photo.has_spoiler || photo.is_secret {
                None
            } else {
                preferred_photo_file_id(photo, prefer_large)
            }
        }
        MessageContent::Video(video) => {
            if video.has_spoiler || video.is_secret {
                None
            } else {
                video.thumb.file_id()
            }
        }
        MessageContent::Animation(anim) => {
            if anim.has_spoiler || anim.is_secret {
                None
            } else {
                anim.thumb.file_id()
            }
        }
        MessageContent::VideoNote(note) => {
            (!note.is_secret).then_some(note.thumb_file_id).flatten()
        }
        MessageContent::Audio(audio) => audio.album_cover_thumbnail.as_ref().map(|t| t.file_id),
        MessageContent::Document(doc) => doc.thumbnail.as_ref().map(|t| t.file_id),
        _ => None,
    }?;
    file_needs_download(session, candidate, media_roots).then_some(candidate)
}

/// Collects deduplicated uncached media `FileId`s for visible Newsfeed posts
/// and sponsored messages so the view can queue `download_file` requests.
pub(super) fn collect_uncached_media_files(
    messages: &[ParsedMessage],
    ads: &[SponsoredMessage],
    session: &Session,
    media_roots: &[PathBuf],
    prefer_large: bool,
) -> Vec<FileId> {
    let mut out = Vec::new();
    let mut push_unique = |id: FileId| {
        if !out.contains(&id) {
            out.push(id);
        }
    };
    for msg in messages {
        if let Some(fid) =
            content_download_file_id(&msg.content, session, media_roots, prefer_large)
        {
            push_unique(fid);
        }
    }
    for ad in ads {
        if let Some(ref photo) = ad.sponsor.photo
            && let Some(fid) = preferred_photo_file_id(photo, false)
            && file_needs_download(session, fid, media_roots)
        {
            push_unique(fid);
        }
        if let Some(fid) = content_download_file_id(&ad.content, session, media_roots, prefer_large)
        {
            push_unique(fid);
        }
    }
    out
}

/// Extracts renderable preview metadata from one `MessageContent`, if it
/// carries media.
pub(super) fn extract_media_preview(
    content: &MessageContent,
    session: Option<&Session>,
    media_roots: &[PathBuf],
    prefer_large: bool,
) -> Option<MediaPreview> {
    let file_type = media_type_of(content)?;
    let fallback_label = content.preview();
    match content {
        MessageContent::Photo(photo) => {
            let (path, dims) = resolve_photo_path(photo, session, media_roots, prefer_large);
            Some(MediaPreview {
                file_type,
                path,
                minithumbnail: photo
                    .minithumbnail
                    .clone()
                    .filter(|m| !m.data.is_empty() && !photo.has_spoiler && !photo.is_secret),
                dims,
                duration_secs: None,
                icon: IconName::Image,
                label: fallback_label,
                is_spoiler: photo.has_spoiler,
            })
        }
        MessageContent::Video(video) => {
            let path = resolve_file_id(video.thumb.file_id(), session, media_roots);
            let dims = (video.width > 0 && video.height > 0).then_some((video.width, video.height));
            Some(MediaPreview {
                file_type,
                path,
                minithumbnail: video
                    .minithumbnail
                    .clone()
                    .filter(|m| !m.data.is_empty() && !video.has_spoiler && !video.is_secret),
                dims,
                duration_secs: (video.duration > 0).then_some(video.duration),
                icon: IconName::Video,
                label: if video.file_name.is_empty() {
                    fallback_label
                } else {
                    video.file_name.clone()
                },
                is_spoiler: video.has_spoiler,
            })
        }
        MessageContent::Animation(anim) => {
            let path = resolve_file_id(anim.thumb.file_id(), session, media_roots);
            let dims = (anim.width > 0 && anim.height > 0).then_some((anim.width, anim.height));
            Some(MediaPreview {
                file_type,
                path,
                minithumbnail: anim
                    .minithumbnail
                    .clone()
                    .filter(|m| !m.data.is_empty() && !anim.has_spoiler && !anim.is_secret),
                dims,
                duration_secs: None,
                icon: IconName::Film,
                label: fallback_label,
                is_spoiler: anim.has_spoiler,
            })
        }
        MessageContent::VideoNote(note) => {
            let path = resolve_file_id(note.thumb_file_id, session, media_roots);
            let dims = (note.length > 0).then_some((note.length, note.length));
            Some(MediaPreview {
                file_type,
                path,
                minithumbnail: None,
                dims,
                duration_secs: (note.duration > 0).then_some(note.duration),
                icon: IconName::Video,
                label: fallback_label,
                is_spoiler: false,
            })
        }
        MessageContent::Audio(audio) => {
            let path = resolve_file_id(
                audio.album_cover_thumbnail.as_ref().map(|t| t.file_id),
                session,
                media_roots,
            );
            let label = if !audio.title.is_empty() {
                audio.title.clone()
            } else if !audio.file_name.is_empty() {
                audio.file_name.clone()
            } else {
                fallback_label
            };
            Some(MediaPreview {
                file_type,
                path,
                minithumbnail: audio
                    .album_cover_minithumbnail
                    .clone()
                    .filter(|m| !m.data.is_empty()),
                dims: None,
                duration_secs: (audio.duration > 0).then_some(audio.duration),
                icon: IconName::Music,
                label,
                is_spoiler: false,
            })
        }
        MessageContent::VoiceNote(voice) => Some(MediaPreview {
            file_type,
            path: None,
            minithumbnail: None,
            dims: None,
            duration_secs: (voice.duration > 0).then_some(voice.duration),
            icon: IconName::Mic,
            label: fallback_label,
            is_spoiler: false,
        }),
        MessageContent::Document(doc) => {
            let path = resolve_file_id(
                doc.thumbnail.as_ref().map(|t| t.file_id),
                session,
                media_roots,
            );
            let label = if doc.file_name.is_empty() {
                fallback_label
            } else {
                doc.file_name.clone()
            };
            Some(MediaPreview {
                file_type,
                path,
                minithumbnail: doc.minithumbnail.clone().filter(|m| !m.data.is_empty()),
                dims: None,
                duration_secs: None,
                icon: IconName::File,
                label,
                is_spoiler: false,
            })
        }
        _ => None,
    }
}

/// Extracts the primary preview and all album previews for a post or album.
pub(super) fn collect_post_media(
    messages: &[ParsedMessage],
    session: Option<&Session>,
    media_roots: &[PathBuf],
    prefer_large: bool,
) -> Vec<MediaPreview> {
    messages
        .iter()
        .filter_map(|m| extract_media_preview(&m.content, session, media_roots, prefer_large))
        .collect()
}

fn explicit_body_with_entities(content: &MessageContent) -> Option<(&str, &[TextEntity])> {
    let (text, entities) = match content {
        MessageContent::Text(t) => (t.text.as_str(), t.entities.as_slice()),
        MessageContent::Photo(p) => (p.caption.as_str(), p.caption_entities.as_slice()),
        MessageContent::Video(v) => (v.caption.as_str(), v.caption_entities.as_slice()),
        MessageContent::Animation(a) => (a.caption.as_str(), a.caption_entities.as_slice()),
        MessageContent::Document(d) => (d.caption.as_str(), d.caption_entities.as_slice()),
        MessageContent::Audio(a) => (a.caption.as_str(), a.caption_entities.as_slice()),
        MessageContent::VoiceNote(v) => (v.caption.as_str(), v.caption_entities.as_slice()),
        MessageContent::Poll(p) => (p.poll.question.as_str(), &[][..]),
        _ => ("", &[][..]),
    };
    (!text.trim().is_empty()).then_some((text, entities))
}

/// Extracts full text or caption and its entities from one `MessageContent`,
/// falling back to `preview()` with no entities when no text/caption is present.
pub(super) fn content_body_with_entities(content: &MessageContent) -> (String, Vec<TextEntity>) {
    if let Some((text, entities)) = explicit_body_with_entities(content) {
        return (text.to_string(), entities.to_vec());
    }
    (content.preview(), Vec::new())
}

/// Extracts full post body text and entities from a post or album, falling back
/// to `MessageContent::preview()` when no caption/text is present.
pub(super) fn post_body_with_entities(messages: &[ParsedMessage]) -> (String, Vec<TextEntity>) {
    for msg in messages {
        if let Some((text, entities)) = explicit_body_with_entities(&msg.content) {
            return (text.to_string(), entities.to_vec());
        }
    }
    let fallback = messages
        .iter()
        .map(|m| m.content.preview())
        .find(|t| !t.is_empty())
        .unwrap_or_default();
    (fallback, Vec::new())
}

/// Extracts full post body text (not collapsed to one line or truncated at 80
/// chars) from a post or album, falling back to `MessageContent::preview()`
/// when no caption/text is present.
pub(super) fn post_body_text(messages: &[ParsedMessage]) -> String {
    post_body_with_entities(messages).0
}

/// Normalizes whitespace and clamps text for the compact Collapsed row.
pub(super) fn clamp_collapsed_preview(text: &str, has_media: bool) -> String {
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let limit = if has_media {
        COLLAPSED_CHARS_WITH_MEDIA
    } else {
        COLLAPSED_CHARS_TEXT_ONLY
    };
    truncate_on_word_boundary(&normalized, limit).unwrap_or(normalized)
}

/// Truncates a long Expanded post at `EXPANDED_MAX_LINES` or
/// `EXPANDED_MAX_CHARS`, returning `Some((truncated, clamped_entities))` only
/// when cut off.
pub(super) fn truncate_expanded_post_with_entities(
    text: &str,
    entities: &[TextEntity],
) -> Option<(String, Vec<TextEntity>)> {
    let cut = truncate_expanded_post(text)?;
    let prefix_len = cut.strip_suffix('…').unwrap_or(&cut).len();
    let clamped = entities
        .iter()
        .filter(|e| e.utf8_start < prefix_len)
        .map(|e| TextEntity {
            utf8_start: e.utf8_start,
            utf8_end: e.utf8_end.min(prefix_len),
            kind: e.kind.clone(),
        })
        .collect();
    Some((cut, clamped))
}

/// Truncates a long Expanded post at `EXPANDED_MAX_LINES` or
/// `EXPANDED_MAX_CHARS`, returning `Some(truncated)` only when cut off.
pub(super) fn truncate_expanded_post(text: &str) -> Option<String> {
    let line_cut = text.lines().nth(EXPANDED_MAX_LINES).is_some();
    let candidate = if line_cut {
        text.match_indices('\n')
            .nth(EXPANDED_MAX_LINES - 1)
            .and_then(|(idx, _)| text.get(..idx))
            .unwrap_or(text)
    } else {
        text
    };
    if let Some(char_cut) = truncate_on_word_boundary(candidate, EXPANDED_MAX_CHARS) {
        return Some(char_cut);
    }
    if line_cut {
        let trimmed = candidate.trim_end();
        return Some(format!("{trimmed}…"));
    }
    None
}

fn truncate_on_word_boundary(text: &str, max_graphemes: usize) -> Option<String> {
    let mut iter = text.grapheme_indices(true);
    let (byte_end, _) = iter.nth(max_graphemes)?;
    let slice = text.get(..byte_end).unwrap_or(text);
    let trimmed = match slice.rfind(|c: char| c.is_whitespace()) {
        Some(ws) if ws > byte_end / 2 => slice.get(..ws).unwrap_or(slice),
        _ => slice,
    }
    .trim_end();
    Some(format!("{trimmed}…"))
}

/// Compact view/reaction count formatter (`1234` -> `"1.2K"`, `1_200_000` -> `"1.2M"`).
pub(super) fn format_compact_count(count: i32) -> String {
    let n = count.max(0);
    if n >= 1_000_000 {
        format!("{:.1}M", (n as f64) / 1_000_000.0)
    } else if n >= 10_000 {
        format!("{}K", n / 1_000)
    } else if n >= 1_000 {
        format!("{:.1}K", (n as f64) / 1_000.0)
    } else {
        n.to_string()
    }
}

/// Local `HH:MM` timestamp for Newsfeed posts.
pub(super) fn format_newsfeed_time(unix_secs: i32) -> String {
    if unix_secs <= 0 {
        return String::new();
    }
    let civil = quill::local_time::civil_local(unix_secs as i64);
    format!("{:02}:{:02}", civil.hour, civil.minute)
}

/// Renders the small right-side media thumbnail for Collapsed rows (sized from
/// the active density), with an optional duration or album-count overlay pill.
pub(super) fn render_collapsed_media_thumb(
    id: impl Into<ElementId>,
    preview: &MediaPreview,
    album_count: usize,
    side: Pixels,
    theme: &Theme,
) -> Stateful<Div> {
    let mut tile = div()
        .id(id)
        .relative()
        .flex_none()
        .w(side)
        .h(side)
        .rounded_md()
        .overflow_hidden()
        .bg(theme.muted)
        .border_1()
        .border_color(theme.border)
        .flex()
        .items_center()
        .justify_center();

    if preview.is_spoiler {
        tile = tile.child(
            Icon::new(IconName::EyeOff)
                .size(px(18.))
                .text_color(theme.muted_foreground),
        );
    } else if let Some(ref path) = preview.path {
        tile = tile.child(
            img(sized_media(path, (side, side), preview.dims, Fit::Cover))
                .size(side)
                .object_fit(ObjectFit::Cover),
        );
    } else if let Some(ref mini) = preview.minithumbnail {
        tile = tile.child(
            img(mini_image(mini))
                .size(side)
                .object_fit(ObjectFit::Cover),
        );
    } else {
        tile = tile.child(
            Icon::new(preview.icon)
                .size(px(20.))
                .text_color(theme.muted_foreground),
        );
    }

    let badge_text = if album_count > 1 {
        Some(format!("+{album_count}"))
    } else {
        preview.duration_secs.map(format_duration)
    };
    if let Some(badge) = badge_text {
        tile = tile.child(
            div()
                .absolute()
                .bottom(px(3.))
                .right(px(3.))
                .px_1()
                .py(px(1.))
                .rounded_sm()
                .bg(rgba(0x000000c0))
                .text_size(px(10.))
                .font_medium()
                .text_color(rgb(0xffffff))
                .child(badge),
        );
    }
    tile
}

/// Renders a large inline media or album preview for Expanded post/ad cards.
pub(super) fn render_expanded_media_preview(
    id_prefix: String,
    previews: &[MediaPreview],
    total_album_items: usize,
    theme: &Theme,
) -> Option<Stateful<Div>> {
    let first = previews.first()?;
    if previews.len() > 1 {
        let shown: Vec<&MediaPreview> = previews.iter().take(4).collect();
        let remaining = total_album_items.saturating_sub(shown.len());
        let tile_h = px(136.);
        let mut grid = div()
            .id(format!("{id_prefix}-album"))
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .gap_1p5();

        for (row_ix, chunk) in shown.chunks(2).enumerate() {
            let mut row = div().flex().gap_1p5().w_full();
            for (col_ix, item) in chunk.iter().enumerate() {
                let global_ix = row_ix * 2 + col_ix;
                let is_last_overflow = remaining > 0 && global_ix + 1 == shown.len();
                let mut cell = div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h(tile_h)
                    .rounded_md()
                    .overflow_hidden()
                    .bg(theme.muted)
                    .border_1()
                    .border_color(theme.border)
                    .flex()
                    .items_center()
                    .justify_center();

                if item.is_spoiler {
                    cell = cell.child(
                        Icon::new(IconName::EyeOff)
                            .size(px(22.))
                            .text_color(theme.muted_foreground),
                    );
                } else if let Some(ref path) = item.path {
                    cell = cell.child(
                        img(sized_media(path, (px(320.), tile_h), item.dims, Fit::Cover))
                            .size_full()
                            .object_fit(ObjectFit::Cover),
                    );
                } else if let Some(ref mini) = item.minithumbnail {
                    cell = cell.child(
                        img(mini_image(mini))
                            .size_full()
                            .object_fit(ObjectFit::Cover),
                    );
                } else {
                    cell = cell.child(
                        Icon::new(item.icon)
                            .size(px(24.))
                            .text_color(theme.muted_foreground),
                    );
                }

                if let Some(secs) = item.duration_secs {
                    cell = cell.child(duration_pill(format_duration(secs)));
                }
                if is_last_overflow {
                    cell = cell.child(
                        div()
                            .absolute()
                            .inset_0()
                            .bg(rgba(0x00000090))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_base()
                            .font_semibold()
                            .text_color(rgb(0xffffff))
                            .child(format!("+{remaining}")),
                    );
                }
                row = row.child(cell);
            }
            grid = grid.child(row);
        }

        if total_album_items > 1 {
            grid = grid.child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(theme.muted_foreground)
                    .child(tr_with(
                        keys::Q_NEWSFEED_ALBUM_COUNT,
                        &[("count", &total_album_items.to_string())],
                    )),
            );
        }
        return Some(grid);
    }

    // Single media item: visual frame for photo/video/animation, compact card for audio/doc.
    let is_visual = matches!(
        first.file_type,
        NewsfeedMediaType::Photo | NewsfeedMediaType::Video | NewsfeedMediaType::Animation
    );
    if !is_visual && first.path.is_none() && first.minithumbnail.is_none() {
        let mut bar = div()
            .id(format!("{id_prefix}-media"))
            .flex()
            .items_center()
            .gap_2p5()
            .px_3()
            .py_2()
            .rounded_md()
            .bg(theme.muted)
            .border_1()
            .border_color(theme.border)
            .child(Icon::new(first.icon).size(px(18.)).text_color(theme.accent))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .font_medium()
                    .truncate()
                    .text_color(theme.foreground)
                    .child(super::super::bidi_line::one_line_plain(first.label.clone())),
            );
        if let Some(secs) = first.duration_secs {
            bar = bar.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format_duration(secs)),
            );
        }
        return Some(bar);
    }

    let frame_h = match first.dims {
        Some((w, h)) if w > 0 && h > 0 => {
            let ratio = (h as f32) / (w as f32);
            px((620.0 * ratio).clamp(160.0, 280.0))
        }
        _ => px(200.),
    };
    let mut frame = div()
        .id(format!("{id_prefix}-media"))
        .relative()
        .w_full()
        .h(frame_h)
        .rounded_md()
        .overflow_hidden()
        .bg(theme.muted)
        .border_1()
        .border_color(theme.border)
        .flex()
        .items_center()
        .justify_center();

    if first.is_spoiler {
        frame = frame.child(
            Icon::new(IconName::EyeOff)
                .size(px(28.))
                .text_color(theme.muted_foreground),
        );
    } else if let Some(ref path) = first.path {
        frame = frame.child(
            img(sized_media(
                path,
                (px(640.), frame_h),
                first.dims,
                Fit::Cover,
            ))
            .size_full()
            .object_fit(ObjectFit::Cover),
        );
    } else if let Some(ref mini) = first.minithumbnail {
        frame = frame.child(
            img(mini_image(mini))
                .size_full()
                .object_fit(ObjectFit::Cover),
        );
    } else {
        frame = frame.child(
            Icon::new(first.icon)
                .size(px(30.))
                .text_color(theme.muted_foreground),
        );
    }

    if let Some(secs) = first.duration_secs {
        frame = frame.child(duration_pill(format_duration(secs)));
    }
    Some(frame)
}

fn duration_pill(text: String) -> Div {
    div()
        .absolute()
        .bottom(px(6.))
        .right(px(6.))
        .px_1p5()
        .py(px(2.))
        .rounded_sm()
        .bg(rgba(0x000000c8))
        .text_xs()
        .font_medium()
        .text_color(rgb(0xffffff))
        .child(text)
}
