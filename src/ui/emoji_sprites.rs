//! The active emoji set's sprites (parity:emoji-set-style): which emoji
//! of a text the set draws, and the picture of each.
//!
//! The atlas lives on the UI thread (one per thread, so GPUI tests stay
//! apart). A sheet is decoded the first time one of its emoji is asked
//! for, on the background executor; until then that emoji keeps its
//! system glyph, and once the sheet is in every window redraws. A decoded
//! sheet is kept as one small image per emoji, so only what is painted
//! goes to the GPU atlas.
#![deny(clippy::indexing_slicing)]

use std::cell::RefCell;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::*;
use gpui_kit::{TextPictureList, TextPictures};
use quill::emoji_sets_style::catalog::EmojiSetId;
use quill::emoji_sets_style::pack::{Cell, SpritePack, sheet_path, valid_sheet_bytes};
use smallvec::SmallVec;

/// Reads of an unreadable sheet before it stays on the system glyphs, and
/// the wait before the first retry (it doubles: 1, 2, 4, 8 and 16 s, so a
/// disk that stalls for half a minute still gets its sheet).
const READ_ATTEMPTS: u32 = 6;
const RETRY_AFTER: Duration = Duration::from_secs(1);

/// One sheet of the atlas. `Loading` holds the decode (and its retries
/// after a failed read), so dropping the atlas, which a set change does,
/// cancels it.
enum Sheet {
    Missing,
    Loading {
        _decode: Task<()>,
    },
    Ready(Rc<Vec<Option<Arc<RenderImage>>>>),
    /// Every read failed: this sheet's emoji keep the system glyph until
    /// the set is installed again.
    Failed,
}

struct Atlas {
    id: EmojiSetId,
    dir: PathBuf,
    pack: Arc<SpritePack>,
    sheets: RefCell<Vec<Sheet>>,
    /// Wakes the app when a sheet lands.
    app: AsyncApp,
}

thread_local! {
    static ACTIVE: RefCell<Option<Rc<Atlas>>> = const { RefCell::new(None) };
}

fn active() -> Option<Rc<Atlas>> {
    ACTIVE.with(|a| a.try_borrow().ok().and_then(|a| a.clone()))
}

/// The set in use (the system font when none is installed).
pub(super) fn active_set() -> EmojiSetId {
    active().map_or(EmojiSetId::System, |a| a.id)
}

/// Draw emoji from `pack` (unpacked in `dir`), or with the system font for
/// `None`. Pictures of the previous set leave the GPU atlas.
pub(super) fn install(set: Option<(EmojiSetId, PathBuf, Arc<SpritePack>)>, cx: &mut App) {
    // All other text in the app, the fields included, swaps the set's
    // pictures in as it is painted (`gpui::TextPictures`). With the system
    // set there is nothing to ask.
    if set.is_some() {
        cx.set_global(TextPictures(Rc::new(text_pictures)));
    } else if cx.has_global::<TextPictures>() {
        cx.remove_global::<TextPictures>();
    }
    let next = set.map(|(id, dir, pack)| {
        let sheets = (0..pack.sheets).map(|_| Sheet::Missing).collect();
        Rc::new(Atlas {
            id,
            dir,
            pack,
            sheets: RefCell::new(sheets),
            app: cx.to_async(),
        })
    });
    let previous = ACTIVE.with(|a| {
        a.try_borrow_mut()
            .ok()
            .and_then(|mut slot| std::mem::replace(&mut *slot, next))
    });
    if let Some(previous) = previous {
        let sheets = previous
            .sheets
            .try_borrow_mut()
            .map(|mut sheets| std::mem::take(&mut *sheets))
            .unwrap_or_default();
        let images: Vec<Arc<RenderImage>> = sheets
            .into_iter()
            .filter_map(|sheet| match sheet {
                Sheet::Ready(cells) => Some(cells),
                _ => None,
            })
            .flat_map(|cells| cells.iter().flatten().cloned().collect::<Vec<_>>())
            .collect();
        super::image_budget::retire_all(images);
    }
}

/// Start decoding `sheet` if nothing has yet.
fn request(atlas: &Rc<Atlas>, sheet: u16) {
    let missing = atlas
        .sheets
        .try_borrow()
        .is_ok_and(|sheets| matches!(sheets.get(usize::from(sheet)), Some(Sheet::Missing)));
    if !missing {
        return;
    }
    let path = sheet_path(&atlas.dir, sheet);
    let pack = atlas.pack.clone();
    let owner = Rc::downgrade(atlas);
    let decode = atlas.app.spawn(async move |cx| {
        let mut decoded = None;
        for attempt in 0..READ_ATTEMPTS {
            if attempt > 0 {
                // A read that failed once (disk busy, a partial write) is
                // tried again after a growing wait.
                cx.background_executor()
                    .timer(RETRY_AFTER * 2u32.pow(attempt - 1))
                    .await;
            }
            let (path, pack) = (path.clone(), pack.clone());
            decoded = cx
                .background_spawn(async move { decode_sheet(&path, &pack) })
                .await;
            if decoded.is_some() {
                break;
            }
        }
        // The task is dropped with its atlas, so the set is still this one.
        let Some(atlas) = owner.upgrade() else {
            return;
        };
        if let Ok(mut sheets) = atlas.sheets.try_borrow_mut()
            && let Some(slot) = sheets.get_mut(usize::from(sheet))
        {
            *slot = match decoded {
                Some(cells) => Sheet::Ready(Rc::new(cells)),
                None => Sheet::Failed,
            };
        }
        cx.update(|cx| cx.refresh_windows());
    });
    if let Ok(mut sheets) = atlas.sheets.try_borrow_mut()
        && let Some(slot) = sheets.get_mut(usize::from(sheet))
    {
        *slot = Sheet::Loading { _decode: decode };
    }
}

/// A sheet's pixels; `None` when it cannot be decoded, a decoder panic
/// included.
fn load_sheet(bytes: &[u8]) -> Option<image::RgbaImage> {
    quill::thread_guard::run_guarded(|| {
        image::load_from_memory_with_format(bytes, image::ImageFormat::WebP)
            .ok()
            .map(|image| image.to_rgba8())
    })
    .flatten()
}

/// One image per cell of a sheet (empty cells are `None`), BGRA as GPUI
/// draws them.
fn decode_sheet(
    path: &std::path::Path,
    pack: &SpritePack,
) -> Option<Vec<Option<Arc<RenderImage>>>> {
    let bytes = std::fs::read(path).ok()?;
    if !valid_sheet_bytes(&bytes) {
        return None;
    }
    let sheet = load_sheet(&bytes)?;
    let edge = pack.cell;
    let count = pack.columns.saturating_mul(pack.rows);
    let mut cells = Vec::with_capacity(count as usize);
    for index in 0..count {
        let (x, y) = pack.cell_origin(u16::try_from(index).ok()?);
        if x.saturating_add(edge) > sheet.width() || y.saturating_add(edge) > sheet.height() {
            cells.push(None);
            continue;
        }
        let mut cell = image::imageops::crop_imm(&sheet, x, y, edge, edge).to_image();
        if cell.pixels().all(|p| p.0[3] == 0) {
            cells.push(None);
            continue;
        }
        for pixel in cell.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        cells.push(Some(Arc::new(RenderImage::new(SmallVec::from_buf([
            image::Frame::new(cell),
        ])))));
    }
    Some(cells)
}

/// Extract individual preview cells (BGRA) from `pack` in `dir`, reading only
/// the sheets referenced by `emojis`. Missing or unreadable cells are `None`.
/// Blocking; call off the UI thread.
pub(super) fn decode_preview(
    dir: &std::path::Path,
    pack: &SpritePack,
    emojis: &[&str],
) -> Vec<Option<Arc<RenderImage>>> {
    let mut sheets: std::collections::HashMap<u16, Option<image::RgbaImage>> =
        std::collections::HashMap::new();
    let edge = pack.cell;
    emojis
        .iter()
        .map(|emoji| {
            let cell = pack.lookup(emoji)?;
            let sheet = sheets
                .entry(cell.sheet)
                .or_insert_with(|| {
                    let bytes = std::fs::read(sheet_path(dir, cell.sheet)).ok()?;
                    if !valid_sheet_bytes(&bytes) {
                        return None;
                    }
                    load_sheet(&bytes)
                })
                .as_ref()?;
            let (x, y) = pack.cell_origin(cell.index);
            if x.saturating_add(edge) > sheet.width() || y.saturating_add(edge) > sheet.height() {
                return None;
            }
            let mut crop = image::imageops::crop_imm(sheet, x, y, edge, edge).to_image();
            if crop.pixels().all(|p| p.0[3] == 0) {
                return None;
            }
            for pixel in crop.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
            Some(Arc::new(RenderImage::new(SmallVec::from_buf([
                image::Frame::new(crop),
            ]))))
        })
        .collect()
}

fn image_of(atlas: &Rc<Atlas>, cell: Cell) -> Option<Arc<RenderImage>> {
    let sheets = atlas.sheets.try_borrow().ok()?;
    let found = match sheets.get(usize::from(cell.sheet)) {
        Some(Sheet::Ready(cells)) => return cells.get(usize::from(cell.index)).cloned().flatten(),
        Some(Sheet::Missing) => true,
        _ => false,
    };
    drop(sheets);
    if found {
        request(atlas, cell.sheet);
    }
    None
}

/// The picture of one emoji (a grapheme) in the active set, if it draws it
/// and its sheet is decoded.
pub(super) fn sprite(emoji: &str) -> Option<Arc<RenderImage>> {
    let atlas = active()?;
    let cell = quill::emoji_sets_style::split::grapheme_cell(&atlas.pack, emoji)?;
    image_of(&atlas, cell)
}

/// A stretch of text: plain characters, or one emoji's picture.
pub(super) struct SpritePiece {
    pub(super) range: Range<usize>,
    pub(super) image: Option<Arc<RenderImage>>,
}

/// `text` cut at the emoji the active set draws. `None` when the system
/// font draws everything (no set, or no such emoji): callers keep their
/// usual text path, so the default costs nothing.
pub(super) fn pieces(text: &str) -> Option<Vec<SpritePiece>> {
    let atlas = active()?;
    let pieces = quill::emoji_sets_style::split::pieces(&atlas.pack, text)?;
    let mut out: Vec<SpritePiece> = Vec::with_capacity(pieces.len());
    for piece in pieces {
        let image = piece.cell.and_then(|cell| image_of(&atlas, cell));
        // An emoji whose sheet is still decoding reads as text for now.
        match out.last_mut() {
            Some(last) if image.is_none() && last.image.is_none() => {
                last.range.end = piece.range.end
            }
            _ => out.push(SpritePiece {
                range: piece.range,
                image,
            }),
        }
    }
    out.iter().any(|p| p.image.is_some()).then_some(out)
}

/// The stretches of a painted line the active set draws as pictures.
fn text_pictures(text: &str) -> TextPictureList {
    // Asked for every line on every paint: ordinary text stops here.
    if !quill::emoji_sets_style::split::may_hold_emoji(text) {
        return Vec::new();
    }
    pieces(text)
        .into_iter()
        .flatten()
        .filter_map(|piece| Some((piece.range, piece.image?)))
        .collect()
}

/// `child` with its emoji as the system font draws them, whatever set is in
/// use (the system set's own preview in the set picker).
pub(super) fn system_emoji(child: impl IntoElement) -> SystemEmoji {
    SystemEmoji(child.into_any_element())
}

pub(super) struct SystemEmoji(AnyElement);

impl Element for SystemEmoji {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.0.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.without_text_pictures(|window| self.0.paint(window, cx));
    }
}

/// The edge of an emoji picture next to text of `font` size (a glyph's
/// box is a little larger than the font size).
pub(super) fn edge_for(font: Pixels) -> Pixels {
    font * 1.15
}

/// One emoji as a picture `size` wide, when the active set draws it.
pub(super) fn glyph(emoji: &str, size: Pixels) -> Option<AnyElement> {
    let image = sprite(emoji)?;
    Some(
        img(ImageSource::Render(image))
            .size(size)
            .flex_none()
            .object_fit(ObjectFit::Contain)
            .into_any_element(),
    )
}

/// A one-line label whose emoji are the active set's pictures: the text
/// stretches flow in a row and the last one ends in an ellipsis. `None`
/// when there is nothing to draw (the caller keeps its own text), or for
/// right-to-left text, which keeps the bidirectional line (its emoji are
/// swapped as it is painted).
pub(super) fn one_line(text: &str, font: Pixels) -> Option<AnyElement> {
    let shown = quill::display_text::filtered(text);
    let text = shown.as_ref();
    if quill::text::has_rtl_text(text) {
        return None;
    }
    let pieces = pieces(text)?;
    let last_text = pieces.iter().rposition(|p| p.image.is_none());
    let edge = edge_for(font);
    let mut line = div()
        .flex()
        .flex_row()
        .items_center()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap();
    for (position, piece) in pieces.into_iter().enumerate() {
        line = line.child(match piece.image {
            Some(image) => img(ImageSource::Render(image))
                .size(edge)
                .flex_none()
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
            None => {
                let text = text.get(piece.range).unwrap_or_default().to_string();
                let part = div().whitespace_nowrap().child(text);
                if Some(position) == last_text {
                    part.min_w_0().flex_shrink(1.).truncate().into_any_element()
                } else {
                    part.flex_none().into_any_element()
                }
            }
        });
    }
    Some(line.into_any_element())
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "emoji_everywhere_tests.rs"]
mod everywhere_tests;
