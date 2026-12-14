use std::sync::LazyLock;

use anyhow::Result;
use gpui_util::collections::FxHashMap;
use itertools::Itertools;
use windows::Win32::{
    Foundation::{HANDLE, HGLOBAL, HWND},
    System::{
        DataExchange::{
            CloseClipboard, CountClipboardFormats, EmptyClipboard, EnumClipboardFormats,
            GetClipboardData, GetClipboardOwner, GetClipboardFormatNameW, OpenClipboard, RegisterClipboardFormatW,
            SetClipboardData,
        },
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
        Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT},
    },
    UI::Shell::{DragQueryFileW, HDROP},
};
use windows::core::{Owned, PCWSTR};

use gpui::{
    ClipboardEntry, ClipboardItem, ClipboardString, ExternalPaths, Image, ImageFormat, hash,
};

const DRAGDROP_GET_FILES_COUNT: u32 = 0xFFFFFFFF;

static CLIPBOARD_HASH_FORMAT: LazyLock<u32> =
    LazyLock::new(|| register_clipboard_format(windows::core::w!("GPUI internal text hash")));
static CLIPBOARD_METADATA_FORMAT: LazyLock<u32> =
    LazyLock::new(|| register_clipboard_format(windows::core::w!("GPUI internal metadata")));
static CLIPBOARD_SVG_FORMAT: LazyLock<u32> =
    LazyLock::new(|| register_clipboard_format(windows::core::w!("image/svg+xml")));
static CLIPBOARD_GIF_FORMAT: LazyLock<u32> =
    LazyLock::new(|| register_clipboard_format(windows::core::w!("GIF")));
static CLIPBOARD_PNG_FORMAT: LazyLock<u32> =
    LazyLock::new(|| register_clipboard_format(windows::core::w!("PNG")));
static CLIPBOARD_JPG_FORMAT: LazyLock<u32> =
    LazyLock::new(|| register_clipboard_format(windows::core::w!("JFIF")));

static IMAGE_FORMATS_MAP: LazyLock<FxHashMap<u32, ImageFormat>> = LazyLock::new(|| {
    let mut map = FxHashMap::default();
    map.insert(*CLIPBOARD_PNG_FORMAT, ImageFormat::Png);
    map.insert(*CLIPBOARD_GIF_FORMAT, ImageFormat::Gif);
    map.insert(*CLIPBOARD_JPG_FORMAT, ImageFormat::Jpeg);
    map.insert(*CLIPBOARD_SVG_FORMAT, ImageFormat::Svg);
    map
});

fn register_clipboard_format(format: PCWSTR) -> u32 {
    let ret = unsafe { RegisterClipboardFormatW(format) };
    if ret == 0 {
        panic!(
            "Error when registering clipboard format: {}",
            std::io::Error::last_os_error()
        );
    }
    log::debug!(
        "Registered clipboard format {} as {}",
        unsafe { format.display() },
        ret
    );
    ret
}

fn get_clipboard_data(format: u32) -> Option<LockedGlobal> {
    let global = HGLOBAL(unsafe { GetClipboardData(format).ok() }?.0);
    LockedGlobal::lock(global)
}

#[cfg(test)]
pub(crate) fn write_to_clipboard(item: ClipboardItem) {
    write_to_clipboard_as(item, None);
}

/// Writes `item` with `owner` as the clipboard's owner. An owner (the
/// platform's hidden window) gets an image's `CF_DIB` as a promise it
/// renders on `WM_RENDERFORMAT`, so a copy never decodes on the UI thread
/// unless an app pastes the bitmap.
pub(crate) fn write_to_clipboard_as(item: ClipboardItem, owner: Option<HWND>) {
    let Some(_clip) = ClipboardGuard::open_as(owner) else {
        return;
    };

    let result: Result<()> = (|| {
        // Emptying sends our own `WM_DESTROYCLIPBOARD`, which drops any
        // earlier promise.
        unsafe { EmptyClipboard()? };
        for entry in item.entries() {
            match entry {
                ClipboardEntry::String(string) => write_string(string)?,
                ClipboardEntry::Image(image) => {
                    write_image(image)?;
                    // After the image's own formats: the most descriptive
                    // goes first, and Quill's paste takes the first.
                    if owner.is_some() {
                        promise_dib(image);
                    }
                }
                ClipboardEntry::ExternalPaths(_) => {}
            }
        }
        Ok(())
    })();

    if let Err(e) = result {
        log::error!("Failed to write to clipboard: {e}");
    }
}

pub(crate) fn read_from_clipboard() -> Option<ClipboardItem> {
    let _clip = ClipboardGuard::open()?;

    let mut entries = Vec::new();
    let mut have_text = false;
    let mut have_image = false;
    let mut have_files = false;

    let count = unsafe { CountClipboardFormats() };
    let mut format = 0;
    for _ in 0..count {
        format = unsafe { EnumClipboardFormats(format) };

        if !have_text && format == CF_UNICODETEXT.0 as u32 {
            if let Some(entry) = read_string() {
                entries.push(entry);
                have_text = true;
            }
        } else if !have_image && is_image_format(format) {
            if let Some(entry) = read_image(format) {
                entries.push(entry);
                have_image = true;
            }
        } else if !have_files && format == CF_HDROP.0 as u32 {
            if let Some(entry) = read_files() {
                entries.push(entry);
                have_files = true;
            }
        }
    }

    if entries.is_empty() {
        log_unsupported_clipboard_formats();
        return None;
    }
    Some(ClipboardItem { entries })
}

pub(crate) fn with_file_names<F>(hdrop: HDROP, mut f: F)
where
    F: FnMut(String),
{
    let file_count = unsafe { DragQueryFileW(hdrop, DRAGDROP_GET_FILES_COUNT, None) };
    for file_index in 0..file_count {
        let filename_length = unsafe { DragQueryFileW(hdrop, file_index, None) } as usize;
        let mut buffer = vec![0u16; filename_length + 1];
        let ret = unsafe { DragQueryFileW(hdrop, file_index, Some(buffer.as_mut_slice())) };
        if ret == 0 {
            log::error!("unable to read file name of dragged file");
            continue;
        }
        match String::from_utf16(&buffer[0..filename_length]) {
            Ok(file_name) => f(file_name),
            Err(e) => log::error!("dragged file name is not UTF-16: {}", e),
        }
    }
}

fn set_clipboard_bytes<T>(data: &[T], format: u32) -> Result<()> {
    unsafe {
        let global = Owned::new(GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of_val(data))?);
        let ptr = GlobalLock(*global);
        anyhow::ensure!(!ptr.is_null(), "GlobalLock returned null");
        std::ptr::copy_nonoverlapping(data.as_ptr(), ptr as _, data.len());
        GlobalUnlock(*global).ok();
        SetClipboardData(format, Some(HANDLE(global.0)))?;
        // SetClipboardData succeeded — the system now owns the memory.
        std::mem::forget(global);
    }
    Ok(())
}

fn get_clipboard_string(format: u32) -> Option<String> {
    let locked = get_clipboard_data(format)?;
    let bytes = locked.as_bytes();
    let words_len = bytes.len() / std::mem::size_of::<u16>();
    if words_len == 0 {
        return Some(String::new());
    }
    let slice = unsafe { std::slice::from_raw_parts(bytes.as_ptr() as *const u16, words_len) };
    let actual_len = slice.iter().position(|&c| c == 0).unwrap_or(words_len);
    Some(String::from_utf16_lossy(&slice[..actual_len]))
}

fn is_image_format(format: u32) -> bool {
    IMAGE_FORMATS_MAP.contains_key(&format) || format == CF_DIB.0 as u32
}

fn write_string(item: &ClipboardString) -> Result<()> {
    // CF_UNICODETEXT is null-terminated, so replace embedded NUL characters with spaces.
    let text = item.text.replace('\0', " ").replace("\r\n", "\n");
    // Windows applications expect CRLF line endings in CF_UNICODETEXT.
    let wide: Vec<u16> = text
        .replace('\n', "\r\n")
        .encode_utf16()
        .chain(Some(0))
        .collect_vec();
    set_clipboard_bytes(&wide, CF_UNICODETEXT.0 as u32)?;

    if let Some(metadata) = item.metadata.as_ref() {
        let hash_bytes = ClipboardString::text_hash(&text).to_ne_bytes();
        set_clipboard_bytes(&hash_bytes, *CLIPBOARD_HASH_FORMAT)?;

        let wide: Vec<u16> = metadata.encode_utf16().chain(Some(0)).collect_vec();
        set_clipboard_bytes(&wide, *CLIPBOARD_METADATA_FORMAT)?;
    }
    Ok(())
}

fn write_image(item: &Image) -> Result<()> {
    let native_format = match item.format {
        ImageFormat::Svg => Some(*CLIPBOARD_SVG_FORMAT),
        ImageFormat::Gif => Some(*CLIPBOARD_GIF_FORMAT),
        ImageFormat::Png => Some(*CLIPBOARD_PNG_FORMAT),
        ImageFormat::Jpeg => Some(*CLIPBOARD_JPG_FORMAT),
        _ => None,
    };
    if let Some(format) = native_format {
        set_clipboard_bytes(item.bytes(), format)?;
    }

    // Also provide a PNG copy for broad compatibility.
    // SVG can't be rasterized by the image crate, so skip it.
    if item.format != ImageFormat::Svg && native_format != Some(*CLIPBOARD_PNG_FORMAT) {
        if let Some(png_bytes) = convert_to_png(item.bytes(), item.format) {
            set_clipboard_bytes(&png_bytes, *CLIPBOARD_PNG_FORMAT)?;
        }
    }
    Ok(())
}

fn convert_to_png(bytes: &[u8], format: ImageFormat) -> Option<Vec<u8>> {
    let img_format = gpui_to_image_format(format)?;
    let image = image::load_from_memory_with_format(bytes, img_format)
        .map_err(|e| log::warn!("Failed to decode image for PNG conversion: {e}"))
        .ok()?;
    let mut buf = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
        .map_err(|e| log::warn!("Failed to encode PNG: {e}"))
        .ok()?;
    Some(buf)
}

/// A BMP file's BITMAPFILEHEADER, which a `CF_DIB` leaves out.
const BMP_FILE_HEADER_LEN: usize = 14;

/// A 24-bit `CF_DIB` of `bytes`: transparent pixels over white, which is
/// what 24-bit DIB readers expect (they would paste black otherwise).
fn convert_to_dib(bytes: &[u8], format: ImageFormat) -> Option<Vec<u8>> {
    if format == ImageFormat::Bmp {
        return bytes.get(BMP_FILE_HEADER_LEN..).map(<[u8]>::to_vec);
    }
    let img_format = gpui_to_image_format(format)?;
    let image = image::load_from_memory_with_format(bytes, img_format)
        .map_err(|e| log::warn!("Failed to decode image for DIB conversion: {e}"))
        .ok()?
        .to_rgba8();
    let rgb = image::RgbImage::from_fn(image.width(), image.height(), |x, y| {
        let [r, g, b, a] = image.get_pixel(x, y).0;
        let over_white = |c: u8| ((u16::from(c) * u16::from(a) + 255 * (255 - u16::from(a))) / 255) as u8;
        image::Rgb([over_white(r), over_white(g), over_white(b)])
    });
    let mut buf = Vec::new();
    image::DynamicImage::ImageRgb8(rgb)
        .write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Bmp)
        .map_err(|e| log::warn!("Failed to encode BMP: {e}"))
        .ok()?;
    buf.get(BMP_FILE_HEADER_LEN..).map(<[u8]>::to_vec)
}

/// The image whose `CF_DIB` the clipboard holds as a promise
/// (delayed rendering): the bitmap is built only when an app pastes it.
enum ClipboardRender {
    Idle,
    Pending(Image),
}

static CLIPBOARD_RENDER: std::sync::Mutex<ClipboardRender> =
    std::sync::Mutex::new(ClipboardRender::Idle);

fn set_render(next: ClipboardRender) {
    match CLIPBOARD_RENDER.lock() {
        Ok(mut render) => *render = next,
        Err(poisoned) => *poisoned.into_inner() = next,
    }
}

fn take_pending() -> Option<Image> {
    let mut render = CLIPBOARD_RENDER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match std::mem::replace(&mut *render, ClipboardRender::Idle) {
        ClipboardRender::Pending(image) => Some(image),
        ClipboardRender::Idle => None,
    }
}

/// Promises a `CF_DIB` of `image`, rendered on `WM_RENDERFORMAT`. Best
/// effort: without it the other formats still stand.
fn promise_dib(image: &Image) {
    if image.format == ImageFormat::Svg {
        return;
    }
    // SAFETY: the clipboard is open (by `write_to_clipboard`); a null
    // handle asks for delayed rendering.
    match unsafe { SetClipboardData(CF_DIB.0 as u32, None) } {
        Ok(_) => set_render(ClipboardRender::Pending(image.clone())),
        Err(e) => log::warn!("Failed to promise a CF_DIB: {e}"),
    }
}

/// `WM_RENDERFORMAT`: put the promised bitmap on the clipboard, which the
/// asking app holds open. Only `CF_DIB` is ever promised.
pub(crate) fn render_clipboard_format(format: u32) {
    if format != CF_DIB.0 as u32 {
        return;
    }
    let Some(image) = take_pending() else {
        return;
    };
    if let Some(dib) = convert_to_dib(image.bytes(), image.format) {
        if let Err(e) = set_clipboard_bytes(&dib, CF_DIB.0 as u32) {
            log::warn!("Failed to render CF_DIB: {e}");
        }
    }
}

/// `WM_RENDERALLFORMATS` (Quill is quitting while it owns the
/// clipboard): render the promise so the bitmap outlives the process.
pub(crate) fn render_all_clipboard_formats(owner: HWND) {
    // SAFETY: plain clipboard calls on the UI thread.
    unsafe {
        if OpenClipboard(Some(owner)).is_err() {
            return;
        }
        if GetClipboardOwner().ok() == Some(owner) {
            render_clipboard_format(CF_DIB.0 as u32);
        }
        CloseClipboard().ok();
    }
}

/// `WM_DESTROYCLIPBOARD`: someone emptied the clipboard; the promise goes.
pub(crate) fn drop_clipboard_promise() {
    set_render(ClipboardRender::Idle);
}

fn read_string() -> Option<ClipboardEntry> {
    // Normalize to LF so that apps the same line endings on every platform.
    let text = get_clipboard_string(CF_UNICODETEXT.0 as u32)?.replace("\r\n", "\n");
    let metadata = read_clipboard_metadata(&text);
    Some(ClipboardEntry::String(ClipboardString { text, metadata }))
}

fn read_clipboard_metadata(text: &str) -> Option<String> {
    let locked = get_clipboard_data(*CLIPBOARD_HASH_FORMAT)?;
    let hash_bytes: [u8; 8] = locked.as_bytes().get(..8)?.try_into().ok()?;
    let hash = u64::from_ne_bytes(hash_bytes);
    if hash != ClipboardString::text_hash(text) {
        return None;
    }
    get_clipboard_string(*CLIPBOARD_METADATA_FORMAT)
}

fn read_image(format: u32) -> Option<ClipboardEntry> {
    let locked = get_clipboard_data(format)?;
    let (bytes, image_format) = if format == CF_DIB.0 as u32 {
        (convert_dib_to_bmp(locked.as_bytes())?, ImageFormat::Bmp)
    } else {
        let image_format = *IMAGE_FORMATS_MAP.get(&format)?;
        (locked.as_bytes().to_vec(), image_format)
    };
    let id = hash(&bytes);
    Some(ClipboardEntry::Image(Image {
        format: image_format,
        bytes,
        id,
    }))
}

fn read_files() -> Option<ClipboardEntry> {
    let locked = get_clipboard_data(CF_HDROP.0 as u32)?;
    let hdrop = HDROP(locked.ptr as *mut _);
    let mut filenames = Vec::new();
    with_file_names(hdrop, |name| filenames.push(std::path::PathBuf::from(name)));
    Some(ClipboardEntry::ExternalPaths(ExternalPaths(
        filenames.into(),
    )))
}

/// DIB is BMP without the 14-byte BITMAPFILEHEADER. Prepend one.
fn convert_dib_to_bmp(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < 40 {
        return None;
    }

    let header_size = u32::from_le_bytes(dib[0..4].try_into().ok()?);
    let bit_count = u16::from_le_bytes(dib[14..16].try_into().ok()?);
    let compression = u32::from_le_bytes(dib[16..20].try_into().ok()?);

    let color_table_size = if bit_count <= 8 {
        let colors_used = u32::from_le_bytes(dib[32..36].try_into().ok()?);
        (if colors_used == 0 {
            1u32 << bit_count
        } else {
            colors_used
        }) * 4
    } else if compression == 3 {
        12 // BI_BITFIELDS
    } else {
        0
    };

    let pixel_offset = 14 + header_size + color_table_size;
    let file_size = 14 + dib.len() as u32;

    let mut bmp = Vec::with_capacity(file_size as usize);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&file_size.to_le_bytes());
    bmp.extend_from_slice(&[0u8; 4]); // reserved
    bmp.extend_from_slice(&pixel_offset.to_le_bytes());
    bmp.extend_from_slice(dib);
    Some(bmp)
}

fn log_unsupported_clipboard_formats() {
    let count = unsafe { CountClipboardFormats() };
    let mut format = 0;
    for _ in 0..count {
        format = unsafe { EnumClipboardFormats(format) };
        let mut buffer = [0u16; 64];
        unsafe { GetClipboardFormatNameW(format, &mut buffer) };
        let format_name = String::from_utf16_lossy(&buffer);
        log::warn!(
            "Try to paste with unsupported clipboard format: {}, {}.",
            format,
            format_name
        );
    }
}

fn gpui_to_image_format(value: ImageFormat) -> Option<image::ImageFormat> {
    match value {
        ImageFormat::Png => Some(image::ImageFormat::Png),
        ImageFormat::Jpeg => Some(image::ImageFormat::Jpeg),
        ImageFormat::Webp => Some(image::ImageFormat::WebP),
        ImageFormat::Gif => Some(image::ImageFormat::Gif),
        ImageFormat::Bmp => Some(image::ImageFormat::Bmp),
        ImageFormat::Tiff => Some(image::ImageFormat::Tiff),
        other => {
            log::warn!("No image crate equivalent for format: {other:?}");
            None
        }
    }
}

struct ClipboardGuard;

impl ClipboardGuard {
    fn open() -> Option<Self> {
        Self::open_as(None)
    }

    fn open_as(owner: Option<HWND>) -> Option<Self> {
        match unsafe { OpenClipboard(owner) } {
            Ok(()) => Some(Self),
            Err(e) => {
                log::error!("Failed to open clipboard: {e}");
                None
            }
        }
    }
}

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        if let Err(e) = unsafe { CloseClipboard() } {
            log::error!("Failed to close clipboard: {e}");
        }
    }
}

struct LockedGlobal {
    global: HGLOBAL,
    ptr: *const u8,
    size: usize,
}

impl LockedGlobal {
    fn lock(global: HGLOBAL) -> Option<Self> {
        let size = unsafe { GlobalSize(global) };
        let ptr = unsafe { GlobalLock(global) };
        if ptr.is_null() {
            return None;
        }
        Some(Self {
            global,
            ptr: ptr as *const u8,
            size,
        })
    }

    fn as_bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.ptr, self.size) }
    }
}

impl Drop for LockedGlobal {
    fn drop(&mut self) {
        unsafe { GlobalUnlock(self.global).ok() };
    }
}

#[cfg(test)]
pub(crate) fn read_raw_clipboard_text() -> Option<String> {
    let _clip = ClipboardGuard::open()?;
    get_clipboard_string(CF_UNICODETEXT.0 as u32)
}

#[cfg(test)]
mod tests {
    use super::{BMP_FILE_HEADER_LEN, convert_dib_to_bmp, convert_to_dib};
    use gpui::ImageFormat;

    fn png(pixels: &[[u8; 4]], width: u32) -> Vec<u8> {
        let height = pixels.len() as u32 / width;
        let image = image::RgbaImage::from_fn(width, height, |x, y| {
            image::Rgba(pixels[(y * width + x) as usize])
        });
        let mut bytes = Vec::new();
        image
            .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
            .expect("encode png");
        bytes
    }

    fn header_u32(dib: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(dib[at..at + 4].try_into().expect("4 bytes"))
    }

    #[test]
    fn a_png_becomes_a_24_bit_bottom_up_dib_that_reads_back() {
        let pixels = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255], [9, 9, 9, 255]];
        let dib = convert_to_dib(&png(&pixels, 2), ImageFormat::Png).expect("dib");
        assert_eq!(header_u32(&dib, 0), 40, "BITMAPINFOHEADER");
        assert_eq!(u16::from_le_bytes([dib[14], dib[15]]), 24, "24 bpp");
        assert!(i32::from_le_bytes(dib[8..12].try_into().expect("height")) > 0, "bottom-up");
        let bmp = convert_dib_to_bmp(&dib).expect("bmp");
        let back = image::load_from_memory_with_format(&bmp, image::ImageFormat::Bmp)
            .expect("decode")
            .to_rgb8();
        let rgb: Vec<[u8; 3]> = back.pixels().map(|p| p.0).collect();
        assert_eq!(rgb, vec![[255, 0, 0], [0, 255, 0], [0, 0, 255], [9, 9, 9]]);
    }

    #[test]
    fn transparent_pixels_paste_over_white_not_black() {
        let dib = convert_to_dib(&png(&[[0, 0, 0, 0], [0, 0, 0, 128]], 2), ImageFormat::Png)
            .expect("dib");
        let bmp = convert_dib_to_bmp(&dib).expect("bmp");
        let back = image::load_from_memory_with_format(&bmp, image::ImageFormat::Bmp)
            .expect("decode")
            .to_rgb8();
        assert_eq!(back.get_pixel(0, 0).0, [255, 255, 255]);
        assert_eq!(back.get_pixel(1, 0).0, [127, 127, 127]);
    }

    #[test]
    fn a_bmp_source_is_its_own_dib() {
        let bmp = [b"BM".as_slice(), &[0; 12], &[7; 40]].concat();
        assert_eq!(
            convert_to_dib(&bmp, ImageFormat::Bmp).expect("dib"),
            bmp[BMP_FILE_HEADER_LEN..]
        );
    }
}
