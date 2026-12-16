// Modified by the Quill project (2026) from gpui-pre 0.3.9 (Apache-2.0):
// `RenderImage::with_recycler` hands the frames back on drop; `new_releasable`
// and `release_pixels` allow releasing CPU pixels after GPU upload.
// See third_party/gpui/QUILL-CHANGES.md.
use crate::{DevicePixels, Pixels, Result, SharedString, Size, size};
use smallvec::SmallVec;

use image::{Delay, Frame};
use std::{
    borrow::Cow,
    fmt,
    hash::Hash,
    sync::{
        Mutex, MutexGuard,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
};

/// A source of assets for this app to use.
pub trait AssetSource: 'static + Send + Sync {
    /// Load the given asset from the source path.
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>>;

    /// List the assets at the given path.
    fn list(&self, path: &str) -> Result<Vec<SharedString>>;
}

impl AssetSource for () {
    fn load(&self, _path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(None)
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(vec![])
    }
}

/// A unique identifier for the image cache
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct ImageId(pub usize);

#[derive(PartialEq, Eq, Hash, Clone, Copy)]
#[expect(missing_docs)]
pub struct RenderImageParams {
    pub image_id: ImageId,
    pub frame_index: usize,
}

#[derive(Clone, Copy)]
struct FrameMeta {
    size: Size<DevicePixels>,
    delay: Delay,
}

enum PixelStore {
    Static(SmallVec<[Frame; 1]>),
    Releasable(Mutex<SmallVec<[Frame; 1]>>),
}

/// Borrowed or locked access to a `RenderImage`'s frame bytes during atlas upload.
pub(crate) enum PixelGuard<'a> {
    Static(&'a SmallVec<[Frame; 1]>),
    Locked(MutexGuard<'a, SmallVec<[Frame; 1]>>),
}

impl PixelGuard<'_> {
    pub(crate) fn as_bytes(&self, frame_index: usize) -> Option<&[u8]> {
        let frames = match self {
            Self::Static(frames) => *frames,
            Self::Locked(frames) => frames,
        };
        frames
            .get(frame_index)
            .map(|frame| frame.buffer().as_raw().as_slice())
    }
}

/// A cached and processed image, in BGRA format
pub struct RenderImage {
    /// The ID associated with this image
    pub id: ImageId,
    /// The scale factor of this image on render.
    pub(crate) scale_factor: f32,
    meta: SmallVec<[FrameMeta; 1]>,
    data: PixelStore,
    recycle: Option<Recycle>,
}

/// Takes an image's frames back when the image is dropped.
type Recycle = Box<dyn FnOnce(SmallVec<[Frame; 1]>) + Send + Sync>;

impl PartialEq for RenderImage {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for RenderImage {}

fn frame_meta_from(frames: &[Frame]) -> SmallVec<[FrameMeta; 1]> {
    frames
        .iter()
        .map(|frame| {
            let (width, height) = frame.buffer().dimensions();
            FrameMeta {
                size: size(width.into(), height.into()),
                delay: frame.delay(),
            }
        })
        .collect()
}

impl RenderImage {
    /// Create a new image from the given data.
    pub fn new(data: impl Into<SmallVec<[Frame; 1]>>) -> Self {
        Self::with_store(data.into(), false)
    }

    /// Create an image whose CPU frame buffers can be dropped once uploaded
    /// to the GPU atlas while keeping dimensions and frame metadata intact.
    pub fn new_releasable(data: impl Into<SmallVec<[Frame; 1]>>) -> Self {
        Self::with_store(data.into(), true)
    }

    fn with_store(frames: SmallVec<[Frame; 1]>, releasable: bool) -> Self {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);

        let meta = frame_meta_from(&frames);
        let data = if releasable {
            PixelStore::Releasable(Mutex::new(frames))
        } else {
            PixelStore::Static(frames)
        };
        Self {
            id: ImageId(NEXT_ID.fetch_add(1, SeqCst)),
            scale_factor: 1.0,
            meta,
            data,
            recycle: None,
        }
    }

    /// Hand the frames to `recycle` when the image is dropped, so their
    /// buffers can be filled again instead of freed.
    pub fn with_recycler(
        mut self,
        recycle: impl FnOnce(SmallVec<[Frame; 1]>) + Send + Sync + 'static,
    ) -> Self {
        self.recycle = Some(Box::new(recycle));
        self
    }

    /// Drop the CPU pixel buffers for an image created with [`Self::new_releasable`].
    pub fn release_pixels(&self) {
        if let PixelStore::Releasable(frames) = &self.data {
            let released = {
                let mut guard = frames.lock().unwrap_or_else(|err| err.into_inner());
                if guard.is_empty() {
                    return;
                }
                std::mem::take(&mut *guard)
            };
            drop(released);
        }
    }

    pub(crate) fn lock_pixels(&self) -> PixelGuard<'_> {
        match &self.data {
            PixelStore::Static(frames) => PixelGuard::Static(frames),
            PixelStore::Releasable(frames) => {
                PixelGuard::Locked(frames.lock().unwrap_or_else(|err| err.into_inner()))
            }
        }
    }

    /// Pass this image's byte slice to `f` when still resident on the CPU.
    pub fn with_bytes<R>(&self, frame_index: usize, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
        self.lock_pixels().as_bytes(frame_index).map(f)
    }

    /// Convert this image into a byte slice (returns `None` for releasable images).
    pub fn as_bytes(&self, frame_index: usize) -> Option<&[u8]> {
        match &self.data {
            PixelStore::Static(frames) => frames
                .get(frame_index)
                .map(|frame| frame.buffer().as_raw().as_slice()),
            PixelStore::Releasable(_) => None,
        }
    }

    /// Get the size of this image, in pixels.
    pub fn size(&self, frame_index: usize) -> Size<DevicePixels> {
        self.meta
            .get(frame_index)
            .map(|frame| frame.size)
            .unwrap_or_default()
    }

    /// Get the size of this image, in pixels for display, adjusted for the scale factor.
    pub(crate) fn render_size(&self, frame_index: usize) -> Size<Pixels> {
        self.size(frame_index)
            .map(|v| (v.0 as f32 / self.scale_factor).into())
    }

    /// Get the delay of this frame from the previous
    pub fn delay(&self, frame_index: usize) -> Delay {
        self.meta
            .get(frame_index)
            .map(|frame| frame.delay)
            .unwrap_or(Delay::from_numer_denom_ms(100, 1))
    }

    /// Get the number of frames for this image.
    pub fn frame_count(&self) -> usize {
        self.meta.len()
    }
}

impl Drop for RenderImage {
    fn drop(&mut self) {
        if let Some(recycle) = self.recycle.take() {
            let frames = match &mut self.data {
                PixelStore::Static(frames) => std::mem::take(frames),
                PixelStore::Releasable(frames) => {
                    let mut guard = frames.lock().unwrap_or_else(|err| err.into_inner());
                    std::mem::take(&mut *guard)
                }
            };
            recycle(frames);
        }
    }
}

impl fmt::Debug for RenderImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImageData")
            .field("id", &self.id)
            .field(
                "size",
                &self
                    .meta
                    .first()
                    .map(|m| (m.size.width.0 as u32, m.size.height.0 as u32)),
            )
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smallvec::SmallVec;

    #[test]
    fn empty_render_image_does_not_panic() {
        let image = RenderImage::new(SmallVec::new());
        assert_eq!(image.frame_count(), 0);
        assert_eq!(image.size(0), Size::default());
        assert_eq!(image.as_bytes(0), None);
        assert_eq!(image.render_size(0), Size::default());
        assert_eq!(image.delay(0), Delay::from_numer_denom_ms(100, 1));
        let _ = format!("{image:?}");
    }

    #[test]
    fn releasable_render_image_keeps_metadata_after_release() {
        let buffer = image::RgbaImage::from_pixel(4, 2, image::Rgba([1, 2, 3, 255]));
        let image = RenderImage::new_releasable(SmallVec::from_buf([image::Frame::new(buffer)]));
        assert_eq!(image.frame_count(), 1);
        assert_eq!(image.size(0), size(DevicePixels(4), DevicePixels(2)));
        assert_eq!(image.with_bytes(0, <[u8]>::len), Some(32));

        image.release_pixels();

        assert_eq!(image.with_bytes(0, <[u8]>::len), None);
        assert_eq!(image.frame_count(), 1);
        assert_eq!(image.size(0), size(DevicePixels(4), DevicePixels(2)));
    }
}
