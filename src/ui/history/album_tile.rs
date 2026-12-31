//! One photo or video tile of an album mosaic, drawn like tdesktop's
//! grouped parts (`Photo::drawGrouped`, `Gif::drawGrouped`): the picture
//! (the blurred inline preview until the file is local), a video's
//! duration and play disc, a download disc while a photo is remote, and the
//! spoiler cover until it is revealed. A click opens the viewer, which
//! downloads and plays the item.

use super::super::message_media::{
    MediaCorners, MediaDisc, SpoilerCoverMode, UploadUi, download_fraction, fading_spoiler,
    file_is_downloading, media_disc, photo_display_path, sent_picture, spoiler_cover, upload_layer,
    video_badge,
};
use super::super::spoiler_fx::MediaCover;
use super::*;
use quill::message_a11y::{MediaItemA11y, album_tile_a11y_label, media_spoiler_a11y_label};
use quill::voice::format_voice_duration;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "video_spoiler_tests.rs"]
mod tests;

#[allow(clippy::too_many_arguments)]
pub(in crate::ui) fn album_tile(
    message: &HistoryMessage,
    part: &quill::album::AlbumRect,
    mosaic: (i32, i32),
    mosaic_corners: MediaCorners,
    files: &quill::state::FileMap,
    downloading: &quill::state::DownloadIntents,
    media_roots: &[PathBuf],
    // Which item of the message the tile is (a bought paid-media album
    // holds several under one message id); 0 for ordinary albums.
    item_offset: usize,
    // Album position and sanitized per-item caption for accessibility labels.
    item_a11y: Option<MediaItemA11y>,
    // What a press on the tile that moves picks up, when it may.
    drag: Option<quill::forward_drag::ForwardDrag>,
    // The tile's spoiler cover, while it shows (`spoiler_fx::media_cover`).
    cover: Option<MediaCover>,
    // A history album's tile: where presses find it, and whether it is
    // selected on its own (`album_select`).
    select: Option<TileSelect>,
    // The tile's own send, still going out.
    upload: Option<UploadUi>,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let row_id = (message.id.0 as u64)
        .wrapping_mul(64)
        .wrapping_add(item_offset as u64);
    let corners = mosaic_corners.tile(
        part.x <= 0,
        part.y <= 0,
        part.x + part.width >= mosaic.0,
        part.y + part.height >= mosaic.1,
    );
    let (chat_id, message_id) = (message.chat_id, message.id);
    let size = (px(part.width as f32), px(part.height as f32));
    let covered = matches!(cover, Some(MediaCover::Covered));
    let frame = div()
        .id(("album-tile", row_id))
        .test_support()
        .relative()
        .w(size.0)
        .h(size.1)
        .map(|this| corners.round(this))
        .overflow_hidden();
    let tile_label = album_tile_a11y_label(&message.content, item_a11y.as_ref());
    let tile = if covered {
        let spoiler_mode = if upload.is_some() {
            SpoilerCoverMode::Fading
        } else {
            let spoiler_label = media_spoiler_a11y_label(&message.content, item_a11y.as_ref());
            SpoilerCoverMode::Interactive(spoiler_label.into())
        };
        frame
            .child(spoiler_cover(
                row_id,
                chat_id,
                message_id,
                &message.content,
                files,
                downloading,
                size,
                corners,
                upload.is_some(),
                spoiler_mode,
                cx,
            ))
            .children(
                upload.map(|upload| upload_layer(row_id, upload, Some(size.1), tile_label, cx)),
            )
            .into_any_element()
    } else {
        let media = plain_tile(
            message,
            row_id,
            size,
            corners,
            files,
            downloading,
            media_roots,
            upload.is_some(),
        );
        let media = match cover {
            Some(MediaCover::Fading(opacity)) => {
                // Built outside the animation layer, like a single row's.
                let cover = super::super::anim_layer::with_layer(None, || {
                    spoiler_cover(
                        row_id,
                        chat_id,
                        message_id,
                        &message.content,
                        files,
                        downloading,
                        size,
                        corners,
                        upload.is_some(),
                        SpoilerCoverMode::Fading,
                        cx,
                    )
                });
                fading_spoiler(media, cover, opacity)
            }
            _ => media,
        };
        let upload_context = tile_label.clone();
        frame
            .when(upload.is_none(), |this| {
                this.role(gpui_kit::Role::Button)
                    .aria_label(tile_label)
                    .tab_index(0)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_media_viewer_at(chat_id, message_id, item_offset, cx);
                    }))
            })
            .child(media)
            .children(
                upload.map(|upload| upload_layer(row_id, upload, Some(size.1), upload_context, cx)),
            )
            .into_any_element()
    };
    // A press on a tile that moves picks up that one message (`GroupPart`),
    // not the album; the tile's own click stays on `frame`, inside.
    let mark = select.as_ref().map(|select| select.mark);
    let spot = div()
        .id(("album-drag", row_id))
        .absolute()
        .left(px(part.x as f32))
        .top(px(part.y as f32))
        .w(size.0)
        .h(size.1)
        .child(tile)
        .children(mark.and_then(|mark| {
            let radii = Corners {
                top_left: corners.tl,
                top_right: corners.tr,
                bottom_right: corners.br,
                bottom_left: corners.bl,
            };
            crate::ui::select_check::picked_tile(mark, radii, cx).map(|ring| {
                ring.debug_selector(move || format!("album-tile-selected-{}", message_id.0))
            })
        }))
        .children(mark.and_then(|mark| crate::ui::select_check::tile_check(mark, cx)))
        .children(select.map(|select| select.hits.probe(message_id)));
    super::forward_drag_source::draggable(spot, drag).into_any_element()
}

/// What a history album row needs from the selection: where its tiles
/// note themselves, and each message's own mark.
pub(in crate::ui) struct AlbumSelect {
    pub(in crate::ui) hits: crate::ui::album_select::TileHits,
    pub(in crate::ui) marks: Vec<(MessageId, crate::ui::select_check::Mark)>,
}

impl AlbumSelect {
    pub(in crate::ui) fn tile(&self, id: MessageId) -> TileSelect {
        TileSelect {
            hits: self.hits.clone(),
            mark: self
                .marks
                .iter()
                .find(|(tile, _)| *tile == id)
                .map(|(_, mark)| *mark)
                .unwrap_or_default(),
        }
    }
}

/// What a history album tile needs from the selection.
pub(in crate::ui) struct TileSelect {
    pub(in crate::ui) hits: crate::ui::album_select::TileHits,
    pub(in crate::ui) mark: crate::ui::select_check::Mark,
}

/// The tile's picture and marks with no spoiler over them.
fn plain_tile(
    message: &HistoryMessage,
    row_id: u64,
    (w, h): (Pixels, Pixels),
    corners: MediaCorners,
    files: &quill::state::FileMap,
    downloading: &quill::state::DownloadIntents,
    media_roots: &[PathBuf],
    uploading: bool,
) -> AnyElement {
    let local_path = |ids: &[FileId]| {
        ids.iter().filter(|id| id.0 != 0).find_map(|id| {
            files
                .get(&id.0)
                .and_then(|file| file.usable_path())
                .and_then(|path| sandboxed_display_path(path, media_roots))
        })
    };
    let (path, dims, minithumbnail, disc, duration) = match &message.content {
        MessageContent::Photo(photo) => {
            let open_id = photo.open_file_id().unwrap_or(FileId(0));
            let path = photo_display_path(photo, files, media_roots);
            let disc = path.is_none().then(|| {
                if file_is_downloading(open_id, files, downloading) {
                    MediaDisc::Progress(download_fraction(open_id, files))
                } else {
                    MediaDisc::Download
                }
            });
            let dims = photo
                .largest_size()
                .or_else(|| photo.thumb_size())
                .map(|size| (size.width, size.height));
            (path, dims, photo.minithumbnail.as_ref(), disc, None)
        }
        MessageContent::Video(video) => {
            let play_id = video.play_file_id().unwrap_or(FileId(0));
            let thumb_id = video.still_thumb().unwrap_or(FileId(0));
            let disc = if file_is_downloading(play_id, files, downloading) {
                MediaDisc::Progress(download_fraction(play_id, files))
            } else {
                MediaDisc::Play
            };
            (
                // A still only: the video itself is not a picture.
                local_path(&[thumb_id]),
                Some((video.width, video.height)),
                video.minithumbnail.as_ref(),
                Some(disc),
                Some(format_voice_duration(video.duration)),
            )
        }
        _ => return div().into_any_element(),
    };
    // Under the server's thumbnail while it loads (and until it has
    // downloaded): the one the video went out with.
    let sent = match &message.content {
        MessageContent::Video(video) => sent_picture(video.file_id, files, media_roots),
        _ => None,
    };
    let still = |path: PathBuf, id: &'static str| {
        img(super::super::image_budget::sized_media(
            &path,
            (w, h),
            dims,
            super::super::image_budget::Fit::Cover,
        ))
        .id((id, row_id))
        .absolute()
        .inset_0()
        .w(w)
        .h(h)
        .map(|this| corners.round(this))
        .object_fit(ObjectFit::Cover)
    };
    let under = sent.map(|path| still(path, "album-sent-picture"));
    let picture = path.map(|path| still(path, "album-picture"));
    // The inline preview, soft like a blur, until the picture is local.
    let preview = minithumbnail
        .filter(|mini| !mini.data.is_empty())
        .filter(|_| picture.is_none() && under.is_none())
        .map(|mini| {
            img(super::super::mini_image::mini_image(mini))
                .absolute()
                .inset_0()
                .size_full()
                .map(|this| corners.round(this))
                .object_fit(ObjectFit::Cover)
        });
    div()
        .relative()
        .w(w)
        .h(h)
        .map(|this| corners.round(this))
        .bg(fill_muted())
        .children(preview)
        .children(under)
        .children(picture)
        .children(duration.map(|duration| video_badge(duration, false)))
        .children(disc.filter(|_| !uploading).map(|disc| {
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(media_disc(("album-disc", row_id), disc).test_support())
        }))
        .into_any_element()
}
