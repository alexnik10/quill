// Added by the Quill project (2026) to gpui 0.3.0; licensed Apache-2.0 like the rest
// of this crate. See third_party/gpui/QUILL-CHANGES.md.
//! QUILL: pictures painted in place of stretches of text (Quill's chosen
//! emoji set). The swap happens only when glyphs are painted: shaping,
//! measuring, wrapping, truncation, direction, hit testing, selection and the
//! text itself stay exactly as without it.

use std::{cmp::Ordering, ops::Range, rc::Rc, sync::Arc};

use super::{LineLayout, ShapedGlyph};
use crate::{
    App, Bounds, Corners, Global, Hsla, Pixels, Point, RenderImage, Result, Window, point, px,
    size,
};

/// The stretches of a text to paint as pictures: sorted, not overlapping,
/// each a whole grapheme.
pub type TextPictureList = Vec<(Range<usize>, Arc<RenderImage>)>;

/// The application's source of [`TextPictureList`]s, asked for every line of
/// text as it is painted. It must be cheap for text with nothing to draw.
pub struct TextPictures(pub Rc<dyn Fn(&str) -> TextPictureList>);

impl Global for TextPictures {}

/// The picture's edge relative to the font size: what an emoji's placeholder in
/// message text takes (an em, drawn a tenth larger). A narrower room shrinks
/// it.
const EDGE: f32 = 1.1;

/// The pictures of one line, and where each goes in the row being painted.
pub(crate) struct LinePictures {
    list: TextPictureList,
    painted: Vec<bool>,
    /// Per picture, the start and end x of its stretch in the measured row;
    /// `None` when the row holds none of it.
    extents: Vec<Option<(Pixels, Pixels)>>,
}

impl LinePictures {
    pub(crate) fn of(text: &str, window: &Window, cx: &App) -> Option<Self> {
        if window.plain_text_depth > 0 || text.is_ascii() {
            return None;
        }
        let find = cx.try_global::<TextPictures>()?.0.clone();
        let list = find(text);
        (!list.is_empty()).then(|| Self {
            painted: vec![false; list.len()],
            extents: vec![None; list.len()],
            list,
        })
    }

    /// The picture whose stretch holds the byte `index`.
    fn at(&self, index: usize) -> Option<usize> {
        let ix = self.list.partition_point(|(range, _)| range.end <= index);
        self.list
            .get(ix)
            .filter(|(range, _)| range.start <= index)
            .map(|_| ix)
    }

    /// Work out, once for a row and before its glyphs are painted, the room
    /// each stretch takes: from its leftmost glyph to the next glyph that is
    /// not part of it, or the row's end. One pass over the glyphs in x order,
    /// so a line of many emoji costs no more than its sort.
    pub(crate) fn measure(&mut self, layout: &LineLayout) {
        let mut glyphs: Vec<(Pixels, Option<usize>)> = layout
            .runs
            .iter()
            .flat_map(|run| run.glyphs.iter())
            .map(|glyph| (glyph.position.x, self.at(glyph.index)))
            .collect();
        // Byte-ordered rows are already in x order, which this sort sees.
        glyphs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(Ordering::Equal));
        self.extents.iter_mut().for_each(|extent| *extent = None);
        // Stretches met whose end is not known yet.
        let mut open: Vec<usize> = Vec::new();
        for (x, owner) in glyphs {
            open.retain(|&ix| {
                let Some(Some(extent)) = self.extents.get_mut(ix) else {
                    return false;
                };
                if owner == Some(ix) || x <= extent.0 {
                    return true;
                }
                extent.1 = x;
                false
            });
            if let Some(ix) = owner
                && let Some(slot @ None) = self.extents.get_mut(ix)
            {
                *slot = Some((x, layout.width.max(x)));
                open.push(ix);
            }
        }
    }

    /// Whether `glyph` is part of a stretch drawn as a picture. The first one
    /// met paints it, centred on what [`Self::measure`] found the stretch to
    /// take; `glyph_origin` is where `glyph` would have gone (top of its row).
    /// Text in a fully transparent `color` (a covered spoiler) paints nothing.
    pub(crate) fn take(
        &mut self,
        glyph: &ShapedGlyph,
        color: Hsla,
        font_size: Pixels,
        glyph_origin: Point<Pixels>,
        line_height: Pixels,
        window: &mut Window,
    ) -> Result<bool> {
        let Some(ix) = self.at(glyph.index) else {
            return Ok(false);
        };
        if color.a <= 0. {
            return Ok(true);
        }
        let (Some((_, image)), Some(painted), Some(Some((start, end)))) = (
            self.list.get(ix),
            self.painted.get_mut(ix),
            self.extents.get(ix).copied(),
        ) else {
            return Ok(true);
        };
        if std::mem::replace(painted, true) {
            return Ok(true);
        }
        // Never wider than the room: a font may draw ©️ or ❤️ with a narrow
        // text glyph, and the picture must not cover its neighbours.
        let edge = (font_size * EDGE).min(end - start);
        let left = glyph_origin.x - (glyph.position.x - start);
        let origin = point(
            left + (end - start - edge) / 2.,
            glyph_origin.y + (line_height - edge) / 2.,
        );
        let bounds = Bounds::new(origin, size(edge, edge));
        window.paint_image(
            bounds,
            bounds,
            Corners::all(px(0.)),
            image.clone(),
            0,
            false,
        )?;
        Ok(true)
    }
}
