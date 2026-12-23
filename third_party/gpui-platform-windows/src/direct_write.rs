use std::{
    borrow::Cow,
    ffi::{c_uint, c_void},
    mem::ManuallyDrop,
    ops::Range,
    sync::OnceLock,
};

use anyhow::{Context, Result};
use gpui_util::{ResultExt, collections::FxHashMap, maybe};
use parking_lot::{RwLock, RwLockUpgradableReadGuard};
use smallvec::SmallVec;
use windows::{
    Win32::{
        Foundation::*,
        Globalization::GetUserDefaultLocaleName,
        Graphics::{DirectWrite::*, Gdi::LOGFONTW},
        System::SystemServices::LOCALE_NAME_MAX_LENGTH,
        UI::WindowsAndMessaging::*,
    },
    core::*,
};
use windows_numerics::Vector2;

use gpui::*;

pub(crate) struct FontRenderingParams {
    gamma_ratios: [f32; 4],
    grayscale_enhanced_contrast: f32,
    #[cfg(feature = "d3d11")]
    subpixel_enhanced_contrast: f32,
    #[cfg(feature = "d3d11")]
    is_bgr: bool,
}

#[cfg(feature = "d3d11")]
impl From<&FontRenderingParams> for gpui_renderer_d3d11::FontRenderingParams {
    fn from(params: &FontRenderingParams) -> Self {
        let FontRenderingParams {
            gamma_ratios,
            grayscale_enhanced_contrast,
            subpixel_enhanced_contrast,
            is_bgr,
        } = *params;
        Self {
            gamma_ratios,
            grayscale_enhanced_contrast,
            subpixel_enhanced_contrast,
            is_bgr,
        }
    }
}

/// Returns the process-wide snapshot of DirectWrite's default rendering parameters.
pub(crate) fn system_font_rendering_params() -> &'static FontRenderingParams {
    static PARAMS: OnceLock<FontRenderingParams> = OnceLock::new();
    PARAMS.get_or_init(|| unsafe {
        let factory: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap();
        let params: IDWriteRenderingParams1 =
            factory.CreateRenderingParams().unwrap().cast().unwrap();
        FontRenderingParams {
            gamma_ratios: gpui::get_gamma_correction_ratios(params.GetGamma()),
            grayscale_enhanced_contrast: params.GetGrayscaleEnhancedContrast(),
            #[cfg(feature = "d3d11")]
            subpixel_enhanced_contrast: params.GetEnhancedContrast(),
            #[cfg(feature = "d3d11")]
            is_bgr: params.GetPixelGeometry() == DWRITE_PIXEL_GEOMETRY_BGR,
        }
    })
}

#[derive(Debug)]
struct FontInfo {
    font_family_h: HSTRING,
    font_face: IDWriteFontFace3,
    features: IDWriteTypography,
    fallbacks: Option<IDWriteFontFallback>,
    font_collection: IDWriteFontCollection1,
}

pub(crate) struct DirectWriteTextSystem {
    components: DirectWriteComponents,
    state: RwLock<DirectWriteState>,
}

struct DirectWriteComponents {
    locale: HSTRING,
    factory: IDWriteFactory5,
    in_memory_loader: IDWriteInMemoryFontFileLoader,
    builder: IDWriteFontSetBuilder1,
    text_renderer: TextRendererWrapper,
    system_ui_font_name: SharedString,
    system_subpixel_rendering: bool,
}

impl Drop for DirectWriteComponents {
    fn drop(&mut self) {
        unsafe {
            let _ = self
                .factory
                .UnregisterFontFileLoader(&self.in_memory_loader);
        }
    }
}

struct DirectWriteState {
    system_font_collection: IDWriteFontCollection1,
    custom_font_collection: IDWriteFontCollection1,
    // QUILL: the flags Windows' emoji font lacks, apart from the app's fonts so
    // no font list shows it and `add_fonts` can't drop it.
    // `None` when it failed to load: flags then show as letters.
    flag_font_collection: Option<IDWriteFontCollection1>,
    fonts: Vec<FontInfo>,
    font_to_font_id: FxHashMap<Font, FontId>,
    font_info_cache: FxHashMap<usize, FontId>,
    tab_intervals: FxHashMap<(FontId, Pixels), Pixels>,
    layout_line_scratch: Vec<u16>,
    glyph_utf16_starts_scratch: Vec<usize>,
    index_converter: StringIndexConverter,
}

impl DirectWriteTextSystem {
    pub(crate) fn new() -> Result<Self> {
        Self::with_flag_font(quill_flag_font::FONT)
    }

    fn with_flag_font(flag_font: &'static [u8]) -> Result<Self> {
        let factory: IDWriteFactory5 = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        // The `IDWriteInMemoryFontFileLoader` here is supported starting from
        // Windows 10 Creators Update, which consequently requires the entire
        // `DirectWriteTextSystem` to run on `win10 1703`+.
        let in_memory_loader = unsafe { factory.CreateInMemoryFontFileLoader()? };
        unsafe { factory.RegisterFontFileLoader(&in_memory_loader)? };
        let builder = unsafe { factory.CreateFontSetBuilder()? };
        let mut locale = [0u16; LOCALE_NAME_MAX_LENGTH as usize];
        unsafe { GetUserDefaultLocaleName(&mut locale) };
        let locale = HSTRING::from_wide(&locale);
        let text_renderer = TextRendererWrapper::new(locale.clone());

        let system_subpixel_rendering = get_system_subpixel_rendering();
        let system_ui_font_name = get_system_ui_font_name();
        let components = DirectWriteComponents {
            locale,
            factory,
            in_memory_loader,
            builder,
            text_renderer,
            system_ui_font_name,
            system_subpixel_rendering,
        };

        let system_font_collection = unsafe {
            let mut result = None;
            components
                .factory
                .GetSystemFontCollection(false, &mut result, false)?;
            result.context("Failed to get system font collection")?
        };
        let custom_font_set = unsafe { components.builder.CreateFontSet()? };
        let custom_font_collection = unsafe {
            components
                .factory
                .CreateFontCollectionFromFontSet(&custom_font_set)?
        };

        // QUILL: see `crates/flag-font`. Quill starts without it too.
        let flag_font_collection = load_flag_font(&components, flag_font)
            .context("flags will show as letters: the flag font failed to load")
            .log_err();

        Ok(Self {
            components,
            state: RwLock::new(DirectWriteState {
                system_font_collection,
                custom_font_collection,
                flag_font_collection,
                fonts: Vec::new(),
                font_to_font_id: FxHashMap::default(),
                font_info_cache: FxHashMap::default(),
                tab_intervals: FxHashMap::default(),
                layout_line_scratch: Vec::new(),
                glyph_utf16_starts_scratch: Vec::new(),
                index_converter: StringIndexConverter::default(),
            }),
        })
    }
}

/// QUILL: the flag font in a collection of its own, or an error when
/// DirectWrite can't load it or finds no flag family in it.
fn load_flag_font(
    components: &DirectWriteComponents,
    data: &'static [u8],
) -> Result<IDWriteFontCollection1> {
    unsafe {
        let file = components.in_memory_loader.CreateInMemoryFontFileReference(
            &components.factory,
            data.as_ptr().cast(),
            data.len() as _,
            None,
        )?;
        let builder = components.factory.CreateFontSetBuilder()?;
        builder.AddFontFile(&file)?;
        let collection = components
            .factory
            .CreateFontCollectionFromFontSet(&builder.CreateFontSet()?)?;
        let mut index = 0;
        let mut exists = BOOL(0);
        collection.FindFamilyName(
            &HSTRING::from(quill_flag_font::FAMILY),
            &mut index,
            &mut exists,
        )?;
        anyhow::ensure!(exists.as_bool(), "no {} family", quill_flag_font::FAMILY);
        Ok(collection)
    }
}

impl PlatformTextSystem for DirectWriteTextSystem {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> Result<()> {
        self.state.write().add_fonts(&self.components, fonts)
    }

    fn all_font_names(&self) -> Vec<String> {
        self.state.read().all_font_names(&self.components)
    }

    fn font_id(&self, font: &Font) -> Result<FontId> {
        let lock = self.state.upgradable_read();
        if let Some(font_id) = lock.font_to_font_id.get(font) {
            Ok(*font_id)
        } else {
            RwLockUpgradableReadGuard::upgrade(lock)
                .select_and_cache_font(&self.components, font)
                .with_context(|| format!("Failed to select font: {:?}", font))
        }
    }

    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        self.state.read().font_metrics(font_id)
    }

    fn typographic_bounds(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Bounds<f32>> {
        self.state.read().get_typographic_bounds(font_id, glyph_id)
    }

    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> anyhow::Result<Size<f32>> {
        self.state.read().get_advance(font_id, glyph_id)
    }

    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        self.state.read().glyph_for_char(font_id, ch)
    }

    fn glyph_raster_bounds(
        &self,
        params: &RenderGlyphParams,
    ) -> anyhow::Result<Bounds<DevicePixels>> {
        self.state.read().raster_bounds(&self.components, params)
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> anyhow::Result<(Size<DevicePixels>, Vec<u8>)> {
        self.state
            .read()
            .rasterize_glyph(&self.components, params, raster_bounds)
    }

    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        self.state
            .write()
            .layout_line(&self.components, text, font_size, runs)
            .log_err()
            .unwrap_or(LineLayout {
                font_size,
                ..Default::default()
            })
    }

    fn recommended_rendering_mode(
        &self,
        _font_id: FontId,
        _font_size: Pixels,
    ) -> TextRenderingMode {
        if self.components.system_subpixel_rendering {
            TextRenderingMode::Subpixel
        } else {
            TextRenderingMode::Grayscale
        }
    }
}

impl DirectWriteState {
    fn select_and_cache_font(
        &mut self,
        components: &DirectWriteComponents,
        font: &Font,
    ) -> Option<FontId> {
        let select_font = |this: &mut DirectWriteState, font: &Font| -> Option<FontId> {
            let info = [
                Some(&this.custom_font_collection),
                Some(&this.system_font_collection),
                // QUILL: a shaped flag's face is selected from here.
                this.flag_font_collection.as_ref(),
            ]
                .into_iter()
                .flatten()
                .find_map(|font_collection| unsafe {
                    DirectWriteState::make_font_from_font_collection(
                        font,
                        font_collection,
                        &components.factory,
                        &this.system_font_collection,
                        &components.system_ui_font_name,
                    )
                })?;

            let font_id = FontId(this.fonts.len());
            let font_face_key = info.font_face.cast::<IUnknown>().unwrap().as_raw().addr();
            this.fonts.push(info);
            this.font_info_cache.insert(font_face_key, font_id);
            Some(font_id)
        };

        let mut font_id = select_font(self, font);
        if font_id.is_none() {
            // try updating system fonts and reselect
            let mut collection = None;
            let font_collection_updated = unsafe {
                components
                    .factory
                    .GetSystemFontCollection(false, &mut collection, true)
            }
            .log_err()
            .is_some();
            if font_collection_updated && let Some(collection) = collection {
                self.system_font_collection = collection;
            }
            font_id = select_font(self, font);
        };
        let font_id = font_id?;
        self.font_to_font_id.insert(font.clone(), font_id);
        Some(font_id)
    }

    fn add_fonts(
        &mut self,
        components: &DirectWriteComponents,
        fonts: Vec<Cow<'static, [u8]>>,
    ) -> Result<()> {
        for font_data in fonts {
            match font_data {
                Cow::Borrowed(data) => unsafe {
                    let font_file = components
                        .in_memory_loader
                        .CreateInMemoryFontFileReference(
                            &components.factory,
                            data.as_ptr().cast(),
                            data.len() as _,
                            None,
                        )?;
                    components.builder.AddFontFile(&font_file)?;
                },
                Cow::Owned(data) => unsafe {
                    let font_file = components
                        .in_memory_loader
                        .CreateInMemoryFontFileReference(
                            &components.factory,
                            data.as_ptr().cast(),
                            data.len() as _,
                            None,
                        )?;
                    components.builder.AddFontFile(&font_file)?;
                },
            }
        }
        let set = unsafe { components.builder.CreateFontSet()? };
        let collection = unsafe { components.factory.CreateFontCollectionFromFontSet(&set)? };
        self.custom_font_collection = collection;

        Ok(())
    }

    fn generate_font_fallbacks(
        fallbacks: &FontFallbacks,
        factory: &IDWriteFactory5,
        system_font_collection: &IDWriteFontCollection1,
    ) -> Result<Option<IDWriteFontFallback>> {
        let fallback_list = fallbacks.fallback_list();
        if fallback_list.is_empty() {
            return Ok(None);
        }
        unsafe {
            let builder = factory.CreateFontFallbackBuilder()?;
            let font_set = &system_font_collection.GetFontSet()?;
            let mut unicode_ranges = Vec::new();
            for family_name in fallback_list {
                let family_name = HSTRING::from(family_name);
                let Some(fonts) = font_set
                    .GetMatchingFonts(
                        &family_name,
                        DWRITE_FONT_WEIGHT_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        DWRITE_FONT_STYLE_NORMAL,
                    )
                    .log_err()
                else {
                    continue;
                };
                let Ok(font_face) = fonts.GetFontFaceReference(0) else {
                    continue;
                };
                let font = font_face.CreateFontFace()?;
                let mut count = 0;
                font.GetUnicodeRanges(None, &mut count).ok();
                if count == 0 {
                    continue;
                }
                unicode_ranges.clear();
                unicode_ranges.resize_with(count as usize, DWRITE_UNICODE_RANGE::default);
                let Some(_) = font
                    .GetUnicodeRanges(Some(&mut unicode_ranges), &mut count)
                    .log_err()
                else {
                    continue;
                };
                builder.AddMapping(
                    &unicode_ranges,
                    &[family_name.as_ptr()],
                    None,
                    None,
                    None,
                    1.0,
                )?;
            }
            let system_fallbacks = factory.GetSystemFontFallback()?;
            builder.AddMappings(&system_fallbacks)?;
            Ok(Some(builder.CreateFontFallback()?))
        }
    }

    unsafe fn generate_font_features(
        factory: &IDWriteFactory5,
        font_features: &FontFeatures,
    ) -> Result<IDWriteTypography> {
        let direct_write_features = unsafe { factory.CreateTypography()? };
        apply_font_features(&direct_write_features, font_features)?;
        Ok(direct_write_features)
    }

    unsafe fn make_font_from_font_collection(
        &Font {
            ref family,
            ref features,
            ref fallbacks,
            weight,
            style,
        }: &Font,
        collection: &IDWriteFontCollection1,
        factory: &IDWriteFactory5,
        system_font_collection: &IDWriteFontCollection1,
        system_ui_font_name: &SharedString,
    ) -> Option<FontInfo> {
        const SYSTEM_UI_FONT_NAME: &str = ".SystemUIFont";
        let family = if family == SYSTEM_UI_FONT_NAME {
            system_ui_font_name
        } else {
            gpui::font_name_with_fallbacks_shared(&family, &system_ui_font_name)
        };
        let fontset = unsafe { collection.GetFontSet().log_err()? };
        let font_family_h = HSTRING::from(family.as_str());
        let font = unsafe {
            fontset
                .GetMatchingFonts(
                    &font_family_h,
                    font_weight_to_dwrite(weight),
                    DWRITE_FONT_STRETCH_NORMAL,
                    font_style_to_dwrite(style),
                )
                .log_err()?
        };
        let total_number = unsafe { font.GetFontCount() };
        for index in 0..total_number {
            let res = maybe!({
                let font_face_ref = unsafe { font.GetFontFaceReference(index).log_err()? };
                let font_face = unsafe { font_face_ref.CreateFontFace().log_err()? };
                let direct_write_features =
                    unsafe { Self::generate_font_features(factory, features).log_err()? };
                let fallbacks = fallbacks.as_ref().and_then(|fallbacks| {
                    Self::generate_font_fallbacks(fallbacks, factory, system_font_collection)
                        .log_err()
                        .flatten()
                });
                let font_info = FontInfo {
                    font_family_h: font_family_h.clone(),
                    font_face,
                    features: direct_write_features,
                    fallbacks,
                    font_collection: collection.clone(),
                };
                Some(font_info)
            });
            if res.is_some() {
                return res;
            }
        }
        None
    }

    fn layout_line(
        &mut self,
        components: &DirectWriteComponents,
        text: &str,
        font_size: Pixels,
        font_runs: &[FontRun],
    ) -> Result<LineLayout> {
        let tab_interval = if let Some(first_run) = font_runs.first() {
            let key = (first_run.font_id, font_size);
            let interval = match self.tab_intervals.get(&key).copied() {
                Some(interval) => interval,
                None => {
                    let space = self
                        .glyph_for_char(first_run.font_id, ' ')
                        .context("failed to find the initial font's space glyph")?;
                    let advance = self.get_advance(first_run.font_id, space)?.width;
                    let units_per_em = self.font_metrics(first_run.font_id).units_per_em;
                    let interval = font_size * (4.0 * advance / units_per_em as f32);
                    self.tab_intervals.insert(key, interval);
                    interval
                }
            };
            Some(interval)
        } else {
            None
        };
        // QUILL: DirectWrite's own bidi pass does not keep an isolate (FSI…PDI) apart
        // from the text around it: in `Dana \u{2068}דנה\u{2069}: 5` the colon was drawn
        // left of the name. The runs and their levels come from UAX #9 instead
        // (unicode-bidi, as the contract in crates/text-conformance checks), and
        // DirectWrite shapes each single-direction run on its own, laid side by side in
        // visual order. U+2028/U+2029 are NOT split here (they reach DirectWrite as
        // U+200B in `layout_line_without_separators`) so the line keeps one UAX #9 base
        // direction across separators (checked by `crates/text-conformance`).
        let runs = visual_runs(text);
        if runs.len() > 1 {
            return self.layout_bidi_runs(components, text, font_size, font_runs, &runs, tab_interval);
        }
        let rtl = runs.first().is_some_and(|(_, level)| level % 2 == 1);
        self.layout_line_without_separators(
            components,
            text,
            font_size,
            font_runs,
            tab_interval,
            rtl,
        )
    }

    /// Lays out `text` run by run: `runs` are its single-direction runs in visual order,
    /// left to right, each a byte range and its UAX #9 level.
    fn layout_bidi_runs(
        &mut self,
        components: &DirectWriteComponents,
        text: &str,
        font_size: Pixels,
        font_runs: &[FontRun],
        runs: &[(Range<usize>, u8)],
        tab_interval: Option<Pixels>,
    ) -> Result<LineLayout> {
        let mut line = LineLayout {
            font_size,
            len: text.len(),
            ..Default::default()
        };
        let mut x = px(0.);
        for (range, level) in runs {
            let Some(piece) = text.get(range.clone()) else {
                continue;
            };
            let piece_runs = font_runs_in(font_runs, range.clone());
            let laid_out = self.layout_line_without_separators(
                components,
                piece,
                font_size,
                &piece_runs,
                tab_interval,
                level % 2 == 1,
            )?;
            for mut run in laid_out.runs {
                run.glyphs.translate(range.start, x);
                line.runs.push(run);
            }
            x += laid_out.width;
            if laid_out.ascent > line.ascent {
                line.ascent = laid_out.ascent;
            }
            if laid_out.descent > line.descent {
                line.descent = laid_out.descent;
            }
        }
        line.width = x;
        Ok(line)
    }

    /// Lays out `text` as one line with the base direction `rtl`. Holds no direction
    /// change of its own when called for a run of [`Self::layout_bidi_runs`].
    fn layout_line_without_separators(
        &mut self,
        components: &DirectWriteComponents,
        text: &str,
        font_size: Pixels,
        font_runs: &[FontRun],
        tab_interval: Option<Pixels>,
        rtl: bool,
    ) -> Result<LineLayout> {
        if font_runs.is_empty() {
            return Ok(LineLayout {
                font_size,
                ..Default::default()
            });
        }
        unsafe {
            self.layout_line_scratch.clear();
            // QUILL: DirectWrite breaks the line at U+2028 and U+2029 even without
            // wrapping. A zero-width space stands in for them: it takes no width, has
            // no bidi direction of its own and is one UTF-16 unit like them, so glyph
            // indices still map back to the text.
            self.layout_line_scratch
                .extend(text.encode_utf16().map(|unit| match unit {
                    0x2028 | 0x2029 => 0x200B,
                    unit => unit,
                }));
            // QUILL: subdivision flags are shaped as the flag font's stand-in
            // (`quill_flag_font::stand_in`), which keeps every UTF-16 position.
            // Without the flag font the text stays as it is.
            let flags = match self.flag_font_collection {
                Some(_) => quill_flag_font::flag_ranges(text),
                None => Vec::new(),
            };
            for range in &flags {
                let (Some(before), Some(stand_in)) = (
                    text.get(..range.start),
                    text.get(range.clone())
                        .and_then(quill_flag_font::stand_in),
                ) else {
                    continue;
                };
                let at = before.encode_utf16().count();
                let mut units = [0; 2];
                let units = stand_in.encode_utf16(&mut units);
                if let Some(slot) = self.layout_line_scratch.get_mut(at..at + units.len()) {
                    slot.copy_from_slice(units);
                }
            }
            let text_wide = &*self.layout_line_scratch;

            // DirectWrite lays a paragraph out left to right unless told otherwise; `rtl`
            // is the direction UAX #9 gives the line or the run (see `layout_line`).
            let mut utf8_offset = 0usize;
            let mut utf16_offset = 0u32;
            let text_layout = {
                let first_run = &font_runs[0];
                let font_info = &self.fonts[first_run.font_id.0];
                let collection = &font_info.font_collection;
                let format: IDWriteTextFormat1 = components
                    .factory
                    .CreateTextFormat(
                        &font_info.font_family_h,
                        collection,
                        font_info.font_face.GetWeight(),
                        font_info.font_face.GetStyle(),
                        DWRITE_FONT_STRETCH_NORMAL,
                        font_size.as_f32(),
                        &components.locale,
                    )?
                    .cast()?;
                if let Some(ref fallbacks) = font_info.fallbacks {
                    format.SetFontFallback(fallbacks)?;
                }
                if let Some(tab_interval) = tab_interval {
                    format.SetIncrementalTabStop(tab_interval.as_f32())?;
                }
                if rtl {
                    format.SetReadingDirection(DWRITE_READING_DIRECTION_RIGHT_TO_LEFT)?;
                    format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                }

                // A right-to-left line starts at the right edge of its layout box, so an
                // infinite box would put every run at x = inf. Without wrapping the box
                // only anchors the line; runs are laid side by side from their order.
                let max_width = if rtl { 0.0 } else { f32::INFINITY };
                let layout = components.factory.CreateTextLayout(
                    text_wide,
                    &format,
                    max_width,
                    f32::INFINITY,
                )?;
                let current_text = &text[utf8_offset..(utf8_offset + first_run.len)];
                utf8_offset += first_run.len;
                let current_text_utf16_length = current_text.encode_utf16().count() as u32;
                let text_range = DWRITE_TEXT_RANGE {
                    startPosition: utf16_offset,
                    length: current_text_utf16_length,
                };
                layout.SetTypography(&font_info.features, text_range)?;
                utf16_offset += current_text_utf16_length;

                layout
            };

            let (ascent, descent) = {
                let mut first_metrics = [DWRITE_LINE_METRICS::default(); 4];
                let mut line_count = 0u32;
                text_layout.GetLineMetrics(Some(&mut first_metrics), &mut line_count)?;
                (
                    px(first_metrics[0].baseline),
                    px(first_metrics[0].height - first_metrics[0].baseline),
                )
            };
            let mut break_ligatures = true;
            for run in &font_runs[1..] {
                let font_info = &self.fonts[run.font_id.0];
                let current_text = &text[utf8_offset..(utf8_offset + run.len)];
                utf8_offset += run.len;
                let current_text_utf16_length = current_text.encode_utf16().count() as u32;

                let collection = &font_info.font_collection;
                let text_range = DWRITE_TEXT_RANGE {
                    startPosition: utf16_offset,
                    length: current_text_utf16_length,
                };
                utf16_offset += current_text_utf16_length;
                text_layout.SetFontCollection(collection, text_range)?;
                text_layout.SetFontFamilyName(&font_info.font_family_h, text_range)?;
                let font_size = if break_ligatures {
                    font_size.as_f32().next_up()
                } else {
                    font_size.as_f32()
                };
                text_layout.SetFontSize(font_size, text_range)?;
                text_layout.SetFontStyle(font_info.font_face.GetStyle(), text_range)?;
                text_layout.SetFontWeight(font_info.font_face.GetWeight(), text_range)?;
                text_layout.SetTypography(&font_info.features, text_range)?;

                break_ligatures = !break_ligatures;
            }

            // QUILL: draw flags with the flag font, whatever font the text is in
            // (docs/decisions/windows-flags.md). After the line metrics are read, so
            // a flag leaves the line's height as it was.
            // The font has one face, so bold or italic text asks for it upright
            // and regular: DirectWrite would thicken or slant it otherwise.
            for range in flags {
                let (Some(collection), Some(before), Some(flag)) = (
                    self.flag_font_collection.as_ref(),
                    text.get(..range.start),
                    text.get(range),
                ) else {
                    continue;
                };
                let text_range = DWRITE_TEXT_RANGE {
                    startPosition: before.encode_utf16().count() as u32,
                    length: flag.encode_utf16().count() as u32,
                };
                text_layout.SetFontCollection(collection, text_range)?;
                text_layout.SetFontFamilyName(&HSTRING::from(quill_flag_font::FAMILY), text_range)?;
                text_layout.SetFontWeight(DWRITE_FONT_WEIGHT_NORMAL, text_range)?;
                text_layout.SetFontStyle(DWRITE_FONT_STYLE_NORMAL, text_range)?;
            }

            self.index_converter.reset(text);
            let mut placed = Vec::new();
            let mut renderer_context = RendererContext {
                text_system: self,
                components,
                placed: &mut placed,
                layout: &text_layout,
            };
            text_layout.Draw(
                Some((&raw mut renderer_context).cast::<c_void>().cast_const()),
                &components.text_renderer.0,
                0.0,
                0.0,
            )?;

            // Lay the runs side by side in the order DirectWrite placed them on the
            // line, left to right, whatever order it drew them in.
            placed.sort_by(|a: &PlacedRun, b: &PlacedRun| a.left.total_cmp(&b.left));
            let mut runs = Vec::with_capacity(placed.len());
            let mut x = 0.0f32;
            for PlacedRun {
                advance, mut run, ..
            } in placed
            {
                run.glyphs.translate(0, px(x));
                x += advance;
                if !run.glyphs.is_empty() {
                    runs.push(run);
                }
            }
            let width = px(x);

            Ok(LineLayout {
                font_size,
                width,
                ascent,
                descent,
                runs,
                len: text.len(),
            })
        }
    }

    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        unsafe {
            let font_info = &self.fonts[font_id.0];
            let mut metrics = std::mem::zeroed();
            font_info.font_face.GetMetrics(&mut metrics);

            FontMetrics {
                units_per_em: metrics.Base.designUnitsPerEm as _,
                ascent: metrics.Base.ascent as _,
                descent: -(metrics.Base.descent as f32),
                line_gap: metrics.Base.lineGap as _,
                underline_position: metrics.Base.underlinePosition as _,
                underline_thickness: metrics.Base.underlineThickness as _,
                cap_height: metrics.Base.capHeight as _,
                x_height: metrics.Base.xHeight as _,
                bounding_box: Bounds {
                    origin: Point {
                        x: metrics.glyphBoxLeft as _,
                        y: metrics.glyphBoxBottom as _,
                    },
                    size: Size {
                        width: (metrics.glyphBoxRight - metrics.glyphBoxLeft) as _,
                        height: (metrics.glyphBoxTop - metrics.glyphBoxBottom) as _,
                    },
                },
            }
        }
    }

    fn with_glyph_run<R>(
        &self,
        params: &RenderGlyphParams,
        f: impl FnOnce(&DWRITE_GLYPH_RUN, Vector2) -> R,
    ) -> R {
        let font = &self.fonts[params.font_id.0];
        let glyph_id = [params.glyph_id.0 as u16];
        let advance = [0.0];
        let offset = [DWRITE_GLYPH_OFFSET::default()];
        let glyph_run = DWRITE_GLYPH_RUN {
            fontFace: ManuallyDrop::new(Some(unsafe { std::ptr::read(&***font.font_face) })),
            fontEmSize: params.font_size.as_f32() * params.scale_factor,
            glyphCount: 1,
            glyphIndices: glyph_id.as_ptr(),
            glyphAdvances: advance.as_ptr(),
            glyphOffsets: offset.as_ptr(),
            isSideways: BOOL(0),
            bidiLevel: 0,
        };
        let baseline_origin = Vector2::new(
            params.subpixel_variant.x as f32 / SUBPIXEL_VARIANTS_X as f32,
            params.subpixel_variant.y as f32 / gpui::SUBPIXEL_VARIANTS_Y as f32,
        );
        f(&glyph_run, baseline_origin)
    }

    fn rendering_mode(
        &self,
        params: &RenderGlyphParams,
    ) -> Result<(DWRITE_RENDERING_MODE1, DWRITE_GRID_FIT_MODE)> {
        let font = &self.fonts[params.font_id.0];
        let mut rendering_mode = DWRITE_RENDERING_MODE1::default();
        let mut grid_fit_mode = DWRITE_GRID_FIT_MODE::default();
        unsafe {
            font.font_face.GetRecommendedRenderingMode(
                params.font_size.as_f32() * params.scale_factor,
                96.0,
                96.0,
                None,
                false,
                DWRITE_OUTLINE_THRESHOLD_ANTIALIASED,
                DWRITE_MEASURING_MODE_NATURAL,
                None,
                &mut rendering_mode,
                &mut grid_fit_mode,
            )?;
        }
        // We rasterize into bitmaps, which outline rendering can't produce.
        let rendering_mode = match rendering_mode {
            DWRITE_RENDERING_MODE1_OUTLINE => DWRITE_RENDERING_MODE1_NATURAL_SYMMETRIC,
            mode => mode,
        };
        Ok((rendering_mode, grid_fit_mode))
    }

    fn glyph_analysis(
        &self,
        components: &DirectWriteComponents,
        params: &RenderGlyphParams,
    ) -> Result<IDWriteGlyphRunAnalysis> {
        let (rendering_mode, grid_fit_mode) = self.rendering_mode(params)?;
        let antialias_mode = if params.subpixel_rendering {
            DWRITE_TEXT_ANTIALIAS_MODE_CLEARTYPE
        } else {
            DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE
        };
        self.with_glyph_run(params, |glyph_run, origin| unsafe {
            Ok(components.factory.CreateGlyphRunAnalysis(
                glyph_run,
                None,
                rendering_mode,
                DWRITE_MEASURING_MODE_NATURAL,
                grid_fit_mode,
                antialias_mode,
                origin.X,
                origin.Y,
            )?)
        })
    }

    fn color_layers(
        &self,
        components: &DirectWriteComponents,
        params: &RenderGlyphParams,
    ) -> Result<Vec<ColorLayer>> {
        let (rendering_mode, grid_fit_mode) = self.rendering_mode(params)?;
        self.with_glyph_run(params, |glyph_run, origin| {
            // todo: support formats other than COLR
            let color_runs = match unsafe {
                components.factory.TranslateColorGlyphRun(
                    origin,
                    glyph_run,
                    None,
                    DWRITE_GLYPH_IMAGE_FORMATS_COLR,
                    DWRITE_MEASURING_MODE_NATURAL,
                    None,
                    0,
                )
            } {
                Ok(color_runs) => color_runs,
                Err(error) if error.code() == DWRITE_E_NOCOLOR => return Ok(Vec::new()),
                Err(error) => return Err(error.into()),
            };
            let mut layers = Vec::new();
            while unsafe { color_runs.MoveNext() }?.as_bool() {
                let color_run = unsafe { &*color_runs.GetCurrentRun()? };
                let image_format =
                    color_run.glyphImageFormat & !DWRITE_GLYPH_IMAGE_FORMATS_TRUETYPE;
                if image_format != DWRITE_GLYPH_IMAGE_FORMATS_COLR {
                    continue;
                }
                let analysis = unsafe {
                    components.factory.CreateGlyphRunAnalysis(
                        &color_run.Base.glyphRun,
                        None,
                        rendering_mode,
                        DWRITE_MEASURING_MODE_NATURAL,
                        grid_fit_mode,
                        DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE,
                        color_run.Base.baselineOriginX,
                        color_run.Base.baselineOriginY,
                    )?
                };
                let color = color_run.Base.runColor;
                layers.push(ColorLayer {
                    color: Rgba {
                        r: color.r,
                        g: color.g,
                        b: color.b,
                        a: color.a,
                    },
                    analysis,
                });
            }
            Ok(layers)
        })
    }

    fn raster_bounds(
        &self,
        components: &DirectWriteComponents,
        params: &RenderGlyphParams,
    ) -> Result<Bounds<DevicePixels>> {
        let color_layers = if params.is_emoji {
            self.color_layers(components, params)
                .context("Failed to measure color glyph layers")
                .log_err()
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let analyses: SmallVec<[IDWriteGlyphRunAnalysis; 1]> = if color_layers.is_empty() {
            smallvec::smallvec![self.glyph_analysis(components, params)?]
        } else {
            color_layers
                .into_iter()
                .map(|layer| layer.analysis)
                .collect()
        };
        let texture_type = if params.subpixel_rendering {
            DWRITE_TEXTURE_CLEARTYPE_3x1
        } else {
            DWRITE_TEXTURE_ALIASED_1x1
        };

        let mut union: Option<Bounds<DevicePixels>> = None;
        for analysis in analyses {
            let rect = unsafe { analysis.GetAlphaTextureBounds(texture_type)? };
            let bounds = Bounds::from_corners(
                point(rect.left.into(), rect.top.into()),
                point(rect.right.into(), rect.bottom.into()),
            );
            if !bounds.is_empty() {
                union = Some(union.map_or(bounds, |union| union.union(&bounds)));
            }
        }
        Ok(union.unwrap_or_default())
    }

    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        let font_info = &self.fonts[font_id.0];
        let codepoints = ch as u32;
        let mut glyph_indices = 0u16;
        unsafe {
            font_info
                .font_face
                .GetGlyphIndices(&raw const codepoints, 1, &raw mut glyph_indices)
                .log_err()
        }
        .map(|_| GlyphId(glyph_indices as u32))
    }

    fn rasterize_glyph(
        &self,
        components: &DirectWriteComponents,
        params: &RenderGlyphParams,
        glyph_bounds: Bounds<DevicePixels>,
    ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
        if glyph_bounds.size.width.0 == 0 || glyph_bounds.size.height.0 == 0 {
            anyhow::bail!("glyph bounds are empty");
        }

        let bitmap_data = if params.is_emoji {
            if let Ok(color) = self.rasterize_color(components, params, glyph_bounds) {
                color
            } else {
                let monochrome = self.rasterize_monochrome(components, params, glyph_bounds)?;
                monochrome
                    .into_iter()
                    .flat_map(|pixel| [0, 0, 0, pixel])
                    .collect::<Vec<_>>()
            }
        } else {
            self.rasterize_monochrome(components, params, glyph_bounds)?
        };

        Ok((glyph_bounds.size, bitmap_data))
    }

    fn rasterize_monochrome(
        &self,
        components: &DirectWriteComponents,
        params: &RenderGlyphParams,
        glyph_bounds: Bounds<DevicePixels>,
    ) -> Result<Vec<u8>> {
        let glyph_analysis = self.glyph_analysis(components, params)?;
        if !params.subpixel_rendering {
            let mut bitmap_data =
                vec![0u8; glyph_bounds.size.width.0 as usize * glyph_bounds.size.height.0 as usize];
            unsafe {
                glyph_analysis.CreateAlphaTexture(
                    DWRITE_TEXTURE_ALIASED_1x1,
                    &RECT {
                        left: glyph_bounds.origin.x.0,
                        top: glyph_bounds.origin.y.0,
                        right: glyph_bounds.size.width.0 + glyph_bounds.origin.x.0,
                        bottom: glyph_bounds.size.height.0 + glyph_bounds.origin.y.0,
                    },
                    &mut bitmap_data,
                )?;
            }

            return Ok(bitmap_data);
        }

        let width = glyph_bounds.size.width.0 as usize;
        let height = glyph_bounds.size.height.0 as usize;
        let pixel_count = width * height;

        let mut bitmap_data = vec![0u8; pixel_count * 4];

        unsafe {
            glyph_analysis.CreateAlphaTexture(
                DWRITE_TEXTURE_CLEARTYPE_3x1,
                &RECT {
                    left: glyph_bounds.origin.x.0,
                    top: glyph_bounds.origin.y.0,
                    right: glyph_bounds.size.width.0 + glyph_bounds.origin.x.0,
                    bottom: glyph_bounds.size.height.0 + glyph_bounds.origin.y.0,
                },
                &mut bitmap_data[..pixel_count * 3],
            )?;
        }

        // The output buffer expects RGBA data, so pad the alpha channel with zeros.
        for pixel_ix in (0..pixel_count).rev() {
            let src = pixel_ix * 3;
            let dst = pixel_ix * 4;
            (
                bitmap_data[dst],
                bitmap_data[dst + 1],
                bitmap_data[dst + 2],
                bitmap_data[dst + 3],
            ) = (
                bitmap_data[src],
                bitmap_data[src + 1],
                bitmap_data[src + 2],
                0,
            );
        }

        Ok(bitmap_data)
    }

    fn rasterize_color(
        &self,
        components: &DirectWriteComponents,
        params: &RenderGlyphParams,
        glyph_bounds: Bounds<DevicePixels>,
    ) -> Result<Vec<u8>> {
        let layers = self.color_layers(components, params)?;
        anyhow::ensure!(!layers.is_empty(), "the glyph has no color layers");
        let mut bitmap = ColorGlyphBitmap::new(glyph_bounds.size);
        let rendering_params = system_font_rendering_params();
        let mut coverage = Vec::new();
        for layer in layers {
            let layer_bounds = unsafe {
                layer
                    .analysis
                    .GetAlphaTextureBounds(DWRITE_TEXTURE_ALIASED_1x1)?
            };
            let layer_size = size(
                layer_bounds.right - layer_bounds.left,
                layer_bounds.bottom - layer_bounds.top,
            );
            if layer_size.width <= 0 || layer_size.height <= 0 {
                continue;
            }
            coverage.clear();
            coverage.resize((layer_size.width * layer_size.height) as usize, 0);
            unsafe {
                layer.analysis.CreateAlphaTexture(
                    DWRITE_TEXTURE_ALIASED_1x1,
                    &layer_bounds,
                    &mut coverage,
                )?
            };
            bitmap.composite(
                layer.color,
                bounds(
                    point(
                        layer_bounds.left - glyph_bounds.origin.x.0,
                        layer_bounds.top - glyph_bounds.origin.y.0,
                    ),
                    layer_size,
                ),
                &coverage,
                rendering_params,
            );
        }
        Ok(bitmap.into_straight_bgra())
    }

    fn get_typographic_bounds(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Bounds<f32>> {
        unsafe {
            let font = &self.fonts[font_id.0].font_face;
            let glyph_indices = [glyph_id.0 as u16];
            let mut metrics = [DWRITE_GLYPH_METRICS::default()];
            font.GetDesignGlyphMetrics(glyph_indices.as_ptr(), 1, metrics.as_mut_ptr(), false)?;

            let metrics = &metrics[0];
            let advance_width = metrics.advanceWidth as i32;
            let advance_height = metrics.advanceHeight as i32;
            let left_side_bearing = metrics.leftSideBearing;
            let right_side_bearing = metrics.rightSideBearing;
            let top_side_bearing = metrics.topSideBearing;
            let bottom_side_bearing = metrics.bottomSideBearing;
            let vertical_origin_y = metrics.verticalOriginY;

            let y_offset = vertical_origin_y + bottom_side_bearing - advance_height;
            let width = advance_width - (left_side_bearing + right_side_bearing);
            let height = advance_height - (top_side_bearing + bottom_side_bearing);

            Ok(Bounds {
                origin: Point {
                    x: left_side_bearing as f32,
                    y: y_offset as f32,
                },
                size: Size {
                    width: width as f32,
                    height: height as f32,
                },
            })
        }
    }

    fn get_advance(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Size<f32>> {
        unsafe {
            let font = &self.fonts[font_id.0].font_face;
            let glyph_indices = [glyph_id.0 as u16];
            let mut metrics = [DWRITE_GLYPH_METRICS::default()];
            font.GetDesignGlyphMetrics(glyph_indices.as_ptr(), 1, metrics.as_mut_ptr(), false)?;

            let metrics = &metrics[0];

            Ok(Size {
                width: metrics.advanceWidth as f32,
                height: 0.0,
            })
        }
    }

    fn all_font_names(&self, components: &DirectWriteComponents) -> Vec<String> {
        let mut result =
            get_font_names_from_collection(&self.system_font_collection, &components.locale);
        result.extend(get_font_names_from_collection(
            &self.custom_font_collection,
            &components.locale,
        ));
        result
    }
}

struct ColorLayer {
    color: Rgba,
    analysis: IDWriteGlyphRunAnalysis,
}

struct ColorGlyphBitmap {
    width: usize,
    height: usize,
    blue: Vec<f32>,
    green: Vec<f32>,
    red: Vec<f32>,
    alpha: Vec<f32>,
}

impl ColorGlyphBitmap {
    fn new(size: Size<DevicePixels>) -> Self {
        let width = size.width.0.max(0) as usize;
        let height = size.height.0.max(0) as usize;
        let len = width * height;
        Self {
            width,
            height,
            blue: vec![0.0; len],
            green: vec![0.0; len],
            red: vec![0.0; len],
            alpha: vec![0.0; len],
        }
    }

    fn composite(
        &mut self,
        color: Rgba,
        bounds: Bounds<i32>,
        coverage: &[u8],
        rendering_params: &FontRenderingParams,
    ) {
        let FontRenderingParams {
            gamma_ratios,
            grayscale_enhanced_contrast,
            ..
        } = *rendering_params;
        let Rgba {
            r: red,
            g: green,
            b: blue,
            a: color_alpha,
        } = color;
        let brightness = color_brightness([red, green, blue]);
        let contrast = light_on_dark_contrast(grayscale_enhanced_contrast, brightness);

        let width = self.width as i32;
        let height = self.height as i32;
        let left = bounds.origin.x.clamp(0, width);
        let right = (bounds.origin.x + bounds.size.width).clamp(left, width);
        let top = bounds.origin.y.clamp(0, height);
        let bottom = (bounds.origin.y + bounds.size.height).clamp(top, height);
        let len = (right - left) as usize;
        let skipped_columns = (left - bounds.origin.x) as usize;
        for y in top..bottom {
            let coverage_start =
                (y - bounds.origin.y) as usize * bounds.size.width as usize + skipped_columns;
            let pixel_start = y as usize * self.width + left as usize;
            let pixels = pixel_start..pixel_start + len;
            // Equal-length slices let the compiler drop the bounds checks in the loop below.
            let (
                Some(coverage_row),
                Some(blue_row),
                Some(green_row),
                Some(red_row),
                Some(alpha_row),
            ) = (
                coverage.get(coverage_start..coverage_start + len),
                self.blue.get_mut(pixels.clone()),
                self.green.get_mut(pixels.clone()),
                self.red.get_mut(pixels.clone()),
                self.alpha.get_mut(pixels),
            )
            else {
                log::error!("color glyph layer coverage is smaller than its bounds");
                return;
            };
            for index in 0..len {
                let corrected = apply_alpha_correction(
                    enhance_contrast(coverage_row[index] as f32 / 255.0, contrast),
                    brightness,
                    gamma_ratios,
                );
                let alpha = (corrected * color_alpha).clamp(0.0, 1.0);
                let remaining = 1.0 - alpha;
                blue_row[index] = blue * alpha + blue_row[index] * remaining;
                green_row[index] = green * alpha + green_row[index] * remaining;
                red_row[index] = red * alpha + red_row[index] * remaining;
                alpha_row[index] = alpha + alpha_row[index] * remaining;
            }
        }
    }

    fn into_straight_bgra(self) -> Vec<u8> {
        let len = self.alpha.len();
        let mut bytes = vec![0u8; len * 4];
        let (blue, green, red, alpha) = (
            &self.blue[..len],
            &self.green[..len],
            &self.red[..len],
            &self.alpha[..len],
        );
        for (index, pixel) in bytes.chunks_exact_mut(4).enumerate() {
            let pixel_alpha = alpha[index].clamp(0.0, 1.0);
            let unpremultiply = if pixel_alpha > 0.0 {
                1.0 / pixel_alpha
            } else {
                0.0
            };
            pixel[0] = to_unorm8(blue[index] * unpremultiply);
            pixel[1] = to_unorm8(green[index] * unpremultiply);
            pixel[2] = to_unorm8(red[index] * unpremultiply);
            pixel[3] = to_unorm8(pixel_alpha);
        }
        bytes
    }
}

fn to_unorm8(value: f32) -> u8 {
    // Not `round()`, since SSE2 has no rounding instruction.
    (value.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

// These mirror the functions of the same names in `gpui_renderer_d3d11`'s `shaders.hlsl`.

fn color_brightness([red, green, blue]: [f32; 3]) -> f32 {
    red * 0.30 + green * 0.59 + blue * 0.11
}

fn light_on_dark_contrast(enhanced_contrast: f32, brightness: f32) -> f32 {
    enhanced_contrast * (4.0 * (0.75 - brightness)).clamp(0.0, 1.0)
}

fn enhance_contrast(alpha: f32, contrast: f32) -> f32 {
    alpha * (contrast + 1.0) / (alpha * contrast + 1.0)
}

fn apply_alpha_correction(alpha: f32, brightness: f32, gamma_ratios: [f32; 4]) -> f32 {
    let brightness_adjustment = gamma_ratios[0] * brightness + gamma_ratios[1];
    let correction =
        brightness_adjustment * alpha + (gamma_ratios[2] * brightness + gamma_ratios[3]);
    alpha + alpha * (1.0 - alpha) * correction
}

struct TextRendererWrapper(IDWriteTextRenderer);

impl TextRendererWrapper {
    fn new(locale_str: HSTRING) -> Self {
        let inner = TextRenderer::new(locale_str);
        TextRendererWrapper(inner.into())
    }
}

#[implement(IDWriteTextRenderer)]
struct TextRenderer {
    locale: HSTRING,
}

impl TextRenderer {
    fn new(locale: HSTRING) -> Self {
        TextRenderer { locale }
    }
}

struct RendererContext<'t, 'a, 'b> {
    text_system: &'t mut DirectWriteState,
    components: &'a DirectWriteComponents,
    placed: &'b mut Vec<PlacedRun>,
    layout: &'b IDWriteTextLayout,
}

/// One run as `DrawGlyphRun` saw it: glyph x positions from the run's own left edge,
/// `left` where DirectWrite put that edge on the line, `advance` the run's width.
struct PlacedRun {
    left: f32,
    advance: f32,
    run: ShapedRun,
}

impl PlacedRun {
    /// `origin_x` is DirectWrite's baseline origin: a right-to-left run (odd bidi
    /// level) is drawn leftward from it, so its left edge is one advance before it.
    fn new(origin_x: f32, bidi_level: u32, advance: f32, run: ShapedRun) -> Self {
        let left = if bidi_level % 2 == 1 {
            origin_x - advance
        } else {
            origin_x
        };
        PlacedRun { left, advance, run }
    }
}

#[allow(non_snake_case)]
impl IDWritePixelSnapping_Impl for TextRenderer_Impl {
    fn IsPixelSnappingDisabled(
        &self,
        _clientdrawingcontext: *const ::core::ffi::c_void,
    ) -> windows::core::Result<BOOL> {
        Ok(BOOL(0))
    }

    fn GetCurrentTransform(
        &self,
        _clientdrawingcontext: *const ::core::ffi::c_void,
        transform: *mut DWRITE_MATRIX,
    ) -> windows::core::Result<()> {
        unsafe {
            *transform = DWRITE_MATRIX {
                m11: 1.0,
                m12: 0.0,
                m21: 0.0,
                m22: 1.0,
                dx: 0.0,
                dy: 0.0,
            };
        }
        Ok(())
    }

    fn GetPixelsPerDip(
        &self,
        _clientdrawingcontext: *const ::core::ffi::c_void,
    ) -> windows::core::Result<f32> {
        Ok(1.0)
    }
}

#[allow(non_snake_case)]
impl IDWriteTextRenderer_Impl for TextRenderer_Impl {
    fn DrawGlyphRun(
        &self,
        clientdrawingcontext: *const ::core::ffi::c_void,
        baselineoriginx: f32,
        _baselineoriginy: f32,
        _measuringmode: DWRITE_MEASURING_MODE,
        glyphrun: *const DWRITE_GLYPH_RUN,
        glyphrundescription: *const DWRITE_GLYPH_RUN_DESCRIPTION,
        _clientdrawingeffect: windows::core::Ref<windows::core::IUnknown>,
    ) -> windows::core::Result<()> {
        let glyphrun = unsafe { &*glyphrun };
        let glyph_count = glyphrun.glyphCount as usize;
        let desc = unsafe { &*glyphrundescription };
        let text = match glyph_count {
            0 => Some(unsafe {
                slice_from_nullable(
                    desc.string.as_ptr(),
                    desc.stringLength as usize,
                    "DirectWrite returned a null run string",
                )?
            }),
            _ => None,
        };
        let context = unsafe { &mut *(clientdrawingcontext.cast::<RendererContext>().cast_mut()) };
        let Some(font_face) = glyphrun.fontFace.as_ref() else {
            return Ok(());
        };
        // This `cast()` action here should never fail since we are running on Win10+, and
        // `IDWriteFontFace3` requires Win10
        let Ok(font_face) = &font_face.cast::<IDWriteFontFace3>() else {
            return Err(Error::new(
                DWRITE_E_UNSUPPORTEDOPERATION,
                "Failed to cast font face",
            ));
        };

        let font_face_key = font_face.cast::<IUnknown>().unwrap().as_raw().addr();
        let font_id = context
            .text_system
            .font_info_cache
            .get(&font_face_key)
            .copied()
            // in some circumstances, we might be getting served a FontFace that we did not create ourselves
            // so create a new font from it and cache it accordingly. The usual culprit here seems to be Segoe UI Symbol
            .map_or_else(
                || {
                    let font = font_face_to_font(font_face, &self.locale)
                        .ok_or_else(|| Error::new(DWRITE_E_NOFONT, "Failed to create font"))?;
                    let font_id = match context.text_system.font_to_font_id.get(&font) {
                        Some(&font_id) => font_id,
                        None => context
                            .text_system
                            .select_and_cache_font(context.components, &font)
                            .ok_or_else(|| Error::new(DWRITE_E_NOFONT, "Failed to create font"))?,
                    };
                    context
                        .text_system
                        .font_info_cache
                        .insert(font_face_key, font_id);
                    windows::core::Result::Ok(font_id)
                },
                Ok,
            )?;

        if let Some(text) = text {
            // Tabs have layout advances but no glyph advances. Keep invisible
            // glyphs so LineLayout can map their byte indices to caret positions.
            let mut glyphs = Vec::new();
            let mut run_advance = 0.0f32;
            for (offset, &character) in text.iter().enumerate() {
                if character != u16::from(b'\t') {
                    continue;
                }
                let position = desc.textPosition + offset as u32;
                let mut x = 0.0;
                let mut y = 0.0;
                let mut metrics = DWRITE_HIT_TEST_METRICS::default();
                let mut space = 0;
                unsafe {
                    context.layout.HitTestTextPosition(
                        position,
                        false,
                        &mut x,
                        &mut y,
                        &mut metrics,
                    )?;
                    font_face.GetGlyphIndices(&u32::from(b' '), 1, &mut space)?;
                }
                glyphs.push(ShapedGlyph {
                    id: GlyphId(u32::from(space)),
                    position: point(px(run_advance), px(0.0)),
                    index: context
                        .text_system
                        .index_converter
                        .utf8_ix_for_utf16_ix(position as usize),
                    is_emoji: false,
                });
                run_advance += metrics.width;
            }
            // QUILL: in a right-to-left run (odd bidi level) the first tab typed is the
            // rightmost; mirror the positions and hand them over left to right like the
            // glyph path below.
            if glyphrun.bidiLevel % 2 == 1 {
                let mut widths: Vec<f32> = glyphs
                    .windows(2)
                    .map(|pair| f32::from(pair[1].position.x - pair[0].position.x))
                    .collect();
                if let Some(last) = glyphs.last() {
                    widths.push(run_advance - f32::from(last.position.x));
                }
                let mut pen = run_advance;
                for (glyph, width) in glyphs.iter_mut().zip(widths) {
                    pen -= width;
                    glyph.position.x = px(pen);
                }
                glyphs.reverse();
            }
            if !glyphs.is_empty() {
                context.placed.push(PlacedRun::new(
                    baselineoriginx,
                    glyphrun.bidiLevel,
                    run_advance,
                    ShapedRun {
                        font_id,
                        glyphs: ShapedGlyphs::from_vec(glyphs),
                    },
                ));
            }
        } else {
            let color_font = unsafe { font_face.IsColorFont().as_bool() };

            let glyph_ids = unsafe {
                slice_from_nullable(
                    glyphrun.glyphIndices,
                    glyph_count,
                    "DirectWrite returned a null glyph indices array",
                )?
            };
            let glyph_advances = unsafe {
                slice_from_nullable(
                    glyphrun.glyphAdvances,
                    glyph_count,
                    "DirectWrite returned a null glyph advances array",
                )?
            };
            let glyph_offsets = unsafe {
                slice_from_nullable(
                    glyphrun.glyphOffsets,
                    glyph_count,
                    "DirectWrite returned a null glyph offsets array",
                )?
            };
            let cluster_map = unsafe {
                slice_from_nullable(
                    desc.clusterMap,
                    desc.stringLength as usize,
                    "DirectWrite returned a null cluster map",
                )?
            };

            let glyph_utf16_starts = glyph_utf16_start_indices(
                cluster_map,
                glyph_count,
                &mut context.text_system.glyph_utf16_starts_scratch,
            );
            // A right-to-left run (odd bidi level) lists its glyphs in logical order, and
            // they advance leftward from the run's right edge; a positive advance offset
            // moves a glyph leftward too. Place each glyph at its visual x from the run's
            // left edge and emit the run in visual order, left to right, as cosmic-text and
            // CoreText do.
            let rtl = glyphrun.bidiLevel % 2 == 1;
            let run_advance: f32 = glyph_advances.iter().sum();
            let mut pen = if rtl { run_advance } else { 0.0 };
            let mut glyphs: Vec<_> = glyph_ids
                .iter()
                .zip(glyph_advances.iter())
                .zip(glyph_offsets.iter().zip(glyph_utf16_starts.iter()))
                .map(|((glyph_id, &advance), (offset, &utf16_start))| {
                    let id = GlyphId(*glyph_id as u32);
                    let is_emoji =
                        color_font && is_color_glyph(font_face, id, &context.components.factory);
                    let x = if rtl {
                        pen -= advance;
                        pen - offset.advanceOffset
                    } else {
                        let x = pen + offset.advanceOffset;
                        pen += advance;
                        x
                    };
                    let utf16_idx = desc.textPosition as usize + utf16_start;
                    ShapedGlyph {
                        id,
                        position: point(px(x), px(-offset.ascenderOffset)),
                        index: context
                            .text_system
                            .index_converter
                            .utf8_ix_for_utf16_ix(utf16_idx),
                        is_emoji,
                    }
                })
                .collect();
            // QUILL: the glyphs of one cluster (a letter and its points) can come in
            // either order on screen; hand them over left to right like the rest.
            glyphs.sort_by(|a, b| f32::from(a.position.x).total_cmp(&f32::from(b.position.x)));
            context.placed.push(PlacedRun::new(
                baselineoriginx,
                glyphrun.bidiLevel,
                run_advance,
                ShapedRun {
                    font_id,
                    glyphs: ShapedGlyphs::from_vec(glyphs),
                },
            ));
        }
        Ok(())
    }

    fn DrawUnderline(
        &self,
        _clientdrawingcontext: *const ::core::ffi::c_void,
        _baselineoriginx: f32,
        _baselineoriginy: f32,
        _underline: *const DWRITE_UNDERLINE,
        _clientdrawingeffect: windows::core::Ref<windows::core::IUnknown>,
    ) -> windows::core::Result<()> {
        Err(windows::core::Error::new(
            E_NOTIMPL,
            "DrawUnderline unimplemented",
        ))
    }

    fn DrawStrikethrough(
        &self,
        _clientdrawingcontext: *const ::core::ffi::c_void,
        _baselineoriginx: f32,
        _baselineoriginy: f32,
        _strikethrough: *const DWRITE_STRIKETHROUGH,
        _clientdrawingeffect: windows::core::Ref<windows::core::IUnknown>,
    ) -> windows::core::Result<()> {
        Err(windows::core::Error::new(
            E_NOTIMPL,
            "DrawStrikethrough unimplemented",
        ))
    }

    fn DrawInlineObject(
        &self,
        _clientdrawingcontext: *const ::core::ffi::c_void,
        _originx: f32,
        _originy: f32,
        _inlineobject: windows::core::Ref<IDWriteInlineObject>,
        _issideways: BOOL,
        _isrighttoleft: BOOL,
        _clientdrawingeffect: windows::core::Ref<windows::core::IUnknown>,
    ) -> windows::core::Result<()> {
        Err(windows::core::Error::new(
            E_NOTIMPL,
            "DrawInlineObject unimplemented",
        ))
    }
}

/// Interprets an optional DirectWrite array pointer as a slice, treating a
/// null pointer with a zero length as an empty slice. A null pointer with a
/// nonzero length fails with `null_error_message`.
///
/// # Safety
///
/// When `ptr` is non-null, the caller must guarantee that it points to a valid
/// array of at least `len` elements that outlives the returned slice.
unsafe fn slice_from_nullable<'a, T>(
    ptr: *const T,
    len: usize,
    null_error_message: &str,
) -> windows::core::Result<&'a [T]> {
    if ptr.is_null() {
        if len != 0 {
            return Err(Error::new(E_INVALIDARG, null_error_message));
        }
        Ok(&[])
    } else {
        Ok(unsafe { std::slice::from_raw_parts(ptr, len) })
    }
}

/// Maps UTF-16 offsets to UTF-8 byte offsets in any order, since right-to-left
/// glyph runs visit their clusters in descending text order.
#[derive(Default)]
struct StringIndexConverter {
    /// Empty for ASCII text, where UTF-16 and UTF-8 offsets are equal.
    utf16_to_utf8: Vec<usize>,
    len: usize,
}

impl StringIndexConverter {
    fn reset(&mut self, text: &str) {
        self.len = text.len();
        self.utf16_to_utf8.clear();
        if text.is_ascii() {
            return;
        }
        self.utf16_to_utf8.push(0);
        for (utf8_ix, c) in text.char_indices() {
            self.utf16_to_utf8
                .extend(std::iter::repeat_n(utf8_ix + c.len_utf8(), c.len_utf16()));
        }
    }

    fn utf8_ix_for_utf16_ix(&self, utf16_ix: usize) -> usize {
        if self.utf16_to_utf8.is_empty() {
            return utf16_ix.min(self.len);
        }
        self.utf16_to_utf8
            .get(utf16_ix)
            .copied()
            .unwrap_or(self.len)
    }
}

/// Returns the UTF-16 offset, relative to the run, of the cluster each glyph
/// belongs to. Unlike walking the cluster map forwards, this also handles
/// right-to-left runs, where cluster glyph indices descend.
fn glyph_utf16_start_indices<'a>(
    cluster_map: &[u16],
    glyph_count: usize,
    glyph_utf16_starts: &'a mut Vec<usize>,
) -> &'a [usize] {
    glyph_utf16_starts.clear();
    glyph_utf16_starts.resize(glyph_count, usize::MAX);
    for (utf16_ix, &glyph_ix) in cluster_map.iter().enumerate() {
        if let Some(start) = glyph_utf16_starts.get_mut(glyph_ix as usize) {
            *start = (*start).min(utf16_ix);
        }
    }

    // Glyphs that don't start a cluster belong to the preceding glyph's cluster.
    let mut previous = 0;
    for start in glyph_utf16_starts.iter_mut() {
        if *start == usize::MAX {
            *start = previous;
        } else {
            previous = *start;
        }
    }
    glyph_utf16_starts
}

fn font_style_to_dwrite(style: FontStyle) -> DWRITE_FONT_STYLE {
    match style {
        FontStyle::Normal => DWRITE_FONT_STYLE_NORMAL,
        FontStyle::Italic => DWRITE_FONT_STYLE_ITALIC,
        FontStyle::Oblique => DWRITE_FONT_STYLE_OBLIQUE,
    }
}

fn font_style_from_dwrite(value: DWRITE_FONT_STYLE) -> FontStyle {
    match value.0 {
        0 => FontStyle::Normal,
        1 => FontStyle::Italic,
        2 => FontStyle::Oblique,
        _ => unreachable!(),
    }
}

fn font_weight_to_dwrite(weight: FontWeight) -> DWRITE_FONT_WEIGHT {
    DWRITE_FONT_WEIGHT(weight.0 as i32)
}

fn font_weight_from_dwrite(value: DWRITE_FONT_WEIGHT) -> FontWeight {
    FontWeight(value.0 as f32)
}

fn get_font_names_from_collection(
    collection: &IDWriteFontCollection1,
    locale: &HSTRING,
) -> Vec<String> {
    unsafe {
        let mut result = Vec::new();
        let family_count = collection.GetFontFamilyCount();
        for index in 0..family_count {
            let Some(font_family) = collection.GetFontFamily(index).log_err() else {
                continue;
            };
            let Some(localized_family_name) = font_family.GetFamilyNames().log_err() else {
                continue;
            };
            let Some(family_name) = get_name(localized_family_name, locale).log_err() else {
                continue;
            };
            result.push(family_name);
        }

        result
    }
}

fn font_face_to_font(font_face: &IDWriteFontFace3, locale: &HSTRING) -> Option<Font> {
    let localized_family_name = unsafe { font_face.GetFamilyNames().log_err() }?;
    let family_name = get_name(localized_family_name, locale).log_err()?;
    let weight = unsafe { font_face.GetWeight() };
    let style = unsafe { font_face.GetStyle() };
    Some(Font {
        family: family_name.into(),
        features: FontFeatures::default(),
        weight: font_weight_from_dwrite(weight),
        style: font_style_from_dwrite(style),
        fallbacks: None,
    })
}

// https://learn.microsoft.com/en-us/windows/win32/api/dwrite/ne-dwrite-dwrite_font_feature_tag
fn apply_font_features(
    direct_write_features: &IDWriteTypography,
    features: &FontFeatures,
) -> Result<()> {
    let tag_values = features.tag_value_list();

    // All of these features are enabled by default by DirectWrite.
    // If you want to (and can) peek into the source of DirectWrite
    let mut feature_liga = make_direct_write_feature("liga", 1);
    let mut feature_clig = make_direct_write_feature("clig", 1);
    let mut feature_calt = make_direct_write_feature("calt", 1);

    for (tag, value) in tag_values {
        if tag.as_str() == "liga" && *value == 0 {
            feature_liga.parameter = 0;
            continue;
        }
        if tag.as_str() == "clig" && *value == 0 {
            feature_clig.parameter = 0;
            continue;
        }
        if tag.as_str() == "calt" && *value == 0 {
            feature_calt.parameter = 0;
            continue;
        }

        unsafe {
            direct_write_features.AddFontFeature(make_direct_write_feature(tag, *value))?;
        }
    }
    unsafe {
        direct_write_features.AddFontFeature(feature_liga)?;
        direct_write_features.AddFontFeature(feature_clig)?;
        direct_write_features.AddFontFeature(feature_calt)?;
    }

    Ok(())
}

#[inline]
const fn make_direct_write_feature(feature_name: &str, parameter: u32) -> DWRITE_FONT_FEATURE {
    let tag = make_direct_write_tag(feature_name);
    DWRITE_FONT_FEATURE {
        nameTag: tag,
        parameter,
    }
}

#[inline]
const fn make_open_type_tag(tag_name: &str) -> u32 {
    let bytes = tag_name.as_bytes();
    debug_assert!(bytes.len() == 4);
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

#[inline]
const fn make_direct_write_tag(tag_name: &str) -> DWRITE_FONT_FEATURE_TAG {
    DWRITE_FONT_FEATURE_TAG(make_open_type_tag(tag_name))
}

#[inline]
fn get_name(string: IDWriteLocalizedStrings, locale: &HSTRING) -> Result<String> {
    let mut locale_name_index = 0u32;
    let mut exists = BOOL(0);
    unsafe { string.FindLocaleName(locale, &mut locale_name_index, &mut exists as _)? };
    if !exists.as_bool() {
        unsafe {
            string.FindLocaleName(
                DEFAULT_LOCALE_NAME,
                &mut locale_name_index as _,
                &mut exists as _,
            )?
        };
        anyhow::ensure!(exists.as_bool(), "No localised string for {locale}");
    }

    let name_length = unsafe { string.GetStringLength(locale_name_index) }? as usize;
    let mut name_vec = vec![0u16; name_length + 1];
    unsafe {
        string.GetString(locale_name_index, &mut name_vec)?;
    }

    Ok(String::from_utf16_lossy(&name_vec[..name_length]))
}

fn get_system_subpixel_rendering() -> bool {
    let mut value = c_uint::default();
    let result = unsafe {
        SystemParametersInfoW(
            SPI_GETFONTSMOOTHINGTYPE,
            0,
            Some((&mut value) as *mut c_uint as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS::default(),
        )
    };
    if result.log_err().is_some() {
        value == FE_FONTSMOOTHINGCLEARTYPE
    } else {
        true
    }
}

fn get_system_ui_font_name() -> SharedString {
    unsafe {
        let mut info: LOGFONTW = std::mem::zeroed();
        let font_family = if SystemParametersInfoW(
            SPI_GETICONTITLELOGFONT,
            std::mem::size_of::<LOGFONTW>() as u32,
            Some(&mut info as *mut _ as _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .log_err()
        .is_none()
        {
            // https://learn.microsoft.com/en-us/windows/win32/uxguide/vis-fonts
            // Segoe UI is the Windows font intended for user interface text strings.
            "Segoe UI".into()
        } else {
            let font_name = String::from_utf16_lossy(&info.lfFaceName);
            font_name.trim_matches(char::from(0)).to_owned().into()
        };
        log::info!("Use {} as UI font.", font_family);
        font_family
    }
}

// One would think that with newer DirectWrite method: IDWriteFontFace4::GetGlyphImageFormats
// but that doesn't seem to work for some glyphs, say ❤
fn is_color_glyph(
    font_face: &IDWriteFontFace3,
    glyph_id: GlyphId,
    factory: &IDWriteFactory5,
) -> bool {
    let glyph_run = DWRITE_GLYPH_RUN {
        fontFace: ManuallyDrop::new(Some(unsafe { std::ptr::read(&****font_face) })),
        fontEmSize: 14.0,
        glyphCount: 1,
        glyphIndices: &(glyph_id.0 as u16),
        glyphAdvances: &0.0,
        glyphOffsets: &DWRITE_GLYPH_OFFSET {
            advanceOffset: 0.0,
            ascenderOffset: 0.0,
        },
        isSideways: BOOL(0),
        bidiLevel: 0,
    };
    unsafe {
        factory.TranslateColorGlyphRun(
            Vector2::default(),
            &glyph_run as _,
            None,
            DWRITE_GLYPH_IMAGE_FORMATS_COLR
                | DWRITE_GLYPH_IMAGE_FORMATS_SVG
                | DWRITE_GLYPH_IMAGE_FORMATS_PNG
                | DWRITE_GLYPH_IMAGE_FORMATS_JPEG
                | DWRITE_GLYPH_IMAGE_FORMATS_PREMULTIPLIED_B8G8R8A8,
            DWRITE_MEASURING_MODE_NATURAL,
            None,
            0,
        )
    }
    .is_ok()
}

const DEFAULT_LOCALE_NAME: PCWSTR = windows::core::w!("en-US");


/// The single-direction runs of `text` in visual order, left to right, with their
/// UAX #9 levels. U+2029 counts as a line separator, so the line is one paragraph.
fn visual_runs(text: &str) -> Vec<(Range<usize>, u8)> {
    let analysed: Cow<'_, str> = if text.contains('\u{2029}') {
        text.replace('\u{2029}', "\u{2028}").into()
    } else {
        text.into()
    };
    let bidi = unicode_bidi::BidiInfo::new(&analysed, None);
    let mut runs = Vec::new();
    for paragraph in &bidi.paragraphs {
        let (levels, visual) = bidi.visual_runs(paragraph, paragraph.range.clone());
        for run in visual {
            let level = levels.get(run.start).map_or(0, |level| level.number());
            runs.push((run, level));
        }
    }
    runs
}

/// The font runs that cover the bytes `range` of the line, cut to it.
fn font_runs_in(font_runs: &[FontRun], range: Range<usize>) -> Vec<FontRun> {
    let mut out = Vec::new();
    let mut start = 0;
    for run in font_runs {
        let end = start + run.len;
        let from = start.max(range.start);
        let to = end.min(range.end);
        if from < to {
            out.push(FontRun {
                len: to - from,
                font_id: run.font_id,
            });
        }
        start = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::DirectWriteTextSystem;
    use crate::direct_write::{StringIndexConverter, glyph_utf16_start_indices};
    use anyhow::Result;
    use gpui::{
        Font, FontRun, FontWeight, Pixels, PlatformTextSystem, ShapedLine, TextRun, TextSystem,
        WindowTextSystem, px,
    };
    use std::sync::Arc;
    use windows::Win32::Graphics::DirectWrite::{
        DWRITE_FONT_STRETCH_NORMAL, DWRITE_READING_DIRECTION_RIGHT_TO_LEFT, DWRITE_TEXT_METRICS,
        DWRITE_WORD_WRAPPING_NO_WRAP,
    };

    #[test]
    fn a_flag_font_that_will_not_load_leaves_letters() -> Result<()> {
        let text_system = DirectWriteTextSystem::with_flag_font(b"not a font")?;
        let font_id = text_system.font_id(&gpui::font("Segoe UI"))?;
        let glyphs = |text: &str| {
            let layout = text_system.layout_line(
                text,
                gpui::px(16.),
                &[FontRun {
                    len: text.len(),
                    font_id,
                }],
            );
            layout.runs.iter().map(|run| run.glyphs.len()).sum::<usize>()
        };
        assert_eq!(glyphs("🇦🇱"), 2);
        // Segoe UI Emoji's black flag, not the flag font's stand-in.
        assert_eq!(
            glyphs("\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}"),
            1
        );
        Ok(())
    }

    #[test]
    fn tab_intervals_are_cached_by_font_and_size() -> Result<()> {
        let fonts = DirectWriteTextSystem::new()?;
        let mut entry_count = 0;
        for family in ["Consolas", "Segoe UI"] {
            let font_id = fonts.font_id(&Font {
                family: family.into(),
                ..Default::default()
            })?;
            for font_size in [px(12.0), px(24.0)] {
                fonts.layout_line("abc", font_size, &[FontRun { font_id, len: 3 }]);
                entry_count += 1;
                let interval = {
                    let state = fonts.state.read();
                    assert_eq!(state.tab_intervals.len(), entry_count);
                    state.tab_intervals.get(&(font_id, font_size)).copied()
                };
                assert!(interval.is_some());
                for text in ["def", "\t", "a\tb"] {
                    let layout = fonts.layout_line(
                        text,
                        font_size,
                        &[FontRun {
                            font_id,
                            len: text.len(),
                        }],
                    );
                    let state = fonts.state.read();
                    assert_eq!(state.tab_intervals.len(), entry_count);
                    assert_eq!(
                        state.tab_intervals.get(&(font_id, font_size)).copied(),
                        interval
                    );
                    if text == "\t" {
                        assert_eq!(Some(layout.width), interval);
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn tabs_preserve_native_advances_and_cursor() -> Result<()> {
        let platform_text_system = Arc::new(DirectWriteTextSystem::new()?);
        let text_system =
            WindowTextSystem::new(Arc::new(TextSystem::new(platform_text_system.clone())));
        for family in ["Consolas", "Segoe UI"] {
            let font = Font {
                family: family.into(),
                ..Default::default()
            };
            let font_id = platform_text_system.font_id(&font)?;
            for font_size in [px(12.0), px(16.0)] {
                let format = {
                    let state = platform_text_system.state.read();
                    let font = &state.fonts[font_id.0];
                    unsafe {
                        platform_text_system.components.factory.CreateTextFormat(
                            &font.font_family_h,
                            &font.font_collection,
                            font.font_face.GetWeight(),
                            font.font_face.GetStyle(),
                            DWRITE_FONT_STRETCH_NORMAL,
                            font_size.as_f32(),
                            &platform_text_system.components.locale,
                        )?
                    }
                };
                let tab_interval = text_system
                    .shape_line(
                        "    ".into(),
                        font_size,
                        &[TextRun {
                            len: 4,
                            font: font.clone(),
                            ..Default::default()
                        }],
                        None,
                    )
                    .width;
                unsafe {
                    format.SetIncrementalTabStop(tab_interval.as_f32())?;
                }
                for text in [
                    "ab",
                    "\t",
                    "\t\t",
                    "\t\tab",
                    "a\tb",
                    "abcd\te",
                    "ab\t",
                    "ab\t\t",
                    "a\tb\tc",
                    "é\t𐐀\tz",
                    "a \tb  ",
                    "אב",
                    "aאבb",
                    "a\tאב\tb",
                    "א\t\tב",
                ] {
                    let rtl_line =
                        unicode_bidi::get_base_direction(text) == unicode_bidi::Direction::Rtl;
                    let mut native_metrics = DWRITE_TEXT_METRICS::default();
                    unsafe {
                        let layout = platform_text_system.components.factory.CreateTextLayout(
                            &text.encode_utf16().collect::<Vec<_>>(),
                            &format,
                            if rtl_line { 0.0 } else { f32::INFINITY },
                            f32::INFINITY,
                        )?;
                        if rtl_line {
                            layout.SetReadingDirection(DWRITE_READING_DIRECTION_RIGHT_TO_LEFT)?;
                            layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                        }
                        layout.GetMetrics(&mut native_metrics)?;
                    }
                    // A line that changes direction is shaped run by run (`layout_bidi_runs`),
                    // so a tab after the first run counts its stop from that run's start,
                    // as `BidiParagraph` does on every platform. Only a one-direction line
                    // matches DirectWrite's own layout of the whole line.
                    let one_direction = !(text.contains(is_right_to_left)
                        && text
                            .chars()
                            .any(|character| character.is_ascii_alphabetic()));
                    for split_runs in [false, true] {
                        let runs = if split_runs {
                            text.chars()
                                .map(|character| TextRun {
                                    len: character.len_utf8(),
                                    font: font.clone(),
                                    ..Default::default()
                                })
                                .collect::<Vec<_>>()
                        } else {
                            vec![TextRun {
                                len: text.len(),
                                font: font.clone(),
                                ..Default::default()
                            }]
                        };
                        let shaped = text_system.shape_line(text.into(), font_size, &runs, None);
                        if text.contains(is_right_to_left) {
                            check_right_to_left_tabs(text, &shaped, rtl_line);
                        } else {
                            check_left_to_right_tabs(
                                &text_system,
                                text,
                                &shaped,
                                &font,
                                font_size,
                                tab_interval,
                            );
                        }
                        if one_direction {
                            assert!(
                                (shaped.width
                                    - px(native_metrics.widthIncludingTrailingWhitespace))
                                .abs()
                                    < px(0.001),
                                "{family}, {font_size:?}, {text:?}, {split_runs}: width {:?}, \
                                 DirectWrite {}",
                                shaped.width,
                                native_metrics.widthIncludingTrailingWhitespace
                            );
                        }
                        // The end of a right-to-left line is its left edge.
                        let end_x = if rtl_line { px(0.0) } else { shaped.width };
                        assert_eq!(
                            shaped.x_for_index(text.len()),
                            end_x,
                            "{text:?}: end of line"
                        );
                    }
                }
            }
        }
        Ok(())
    }

    fn is_right_to_left(character: char) -> bool {
        // Hebrew and Arabic.
        ('\u{0590}'..='\u{08FF}').contains(&character)
    }

    /// Left-to-right text sits at logical x offsets: each character at the sum of
    /// the advances before it, each tab out to the next tab stop.
    fn check_left_to_right_tabs(
        text_system: &WindowTextSystem,
        text: &str,
        shaped: &ShapedLine,
        font: &Font,
        font_size: Pixels,
        tab_interval: Pixels,
    ) {
        let family = &font.family;
        let mut cursor = shaped.cursor();
        let mut expected_x = px(0.0);
        for (index, character) in text.char_indices() {
            let end = index + character.len_utf8();
            let expected_end = if character == '\t' {
                tab_interval * ((expected_x / tab_interval).floor() + 1.0)
            } else {
                let character_run = TextRun {
                    len: character.len_utf8(),
                    font: font.clone(),
                    ..Default::default()
                };
                expected_x
                    + text_system
                        .shape_line(
                            character.to_string().into(),
                            font_size,
                            &[character_run],
                            None,
                        )
                        .width
            };
            assert!(
                (shaped.x_for_index(index) - expected_x).abs() < px(0.001),
                "{family}, {font_size:?}, {text:?}, index={index}: \
                 expected {expected_x:?}, got {:?}",
                shaped.x_for_index(index)
            );
            assert_eq!(
                shaped.index_for_x(expected_x + px(0.01)),
                Some(index),
                "{family}, {text:?}, index={index}"
            );
            let piece = cursor.take_until(end);
            assert_eq!(piece.text.as_ref(), character.to_string());
            assert!(
                (piece.width - (expected_end - expected_x)).abs() < px(0.001),
                "{family}, {text:?}, index={index}"
            );
            expected_x = expected_end;
        }
        assert!((shaped.width - expected_x).abs() < px(0.001));
    }

    /// Right-to-left text is placed visually, not at logical x offsets, so check what
    /// a caret needs: every character has one glyph with its own byte index, glyphs run
    /// left to right, a hit test at a glyph finds that glyph's index, and in a
    /// right-to-left line every character, tabs included, sits left of the one typed
    /// before it (UAX #9 L1 gives the tabs the line's level).
    ///
    /// The round trip goes through the glyphs rather than `x_for_index`, which returns
    /// the first glyph in visual order whose index is at least the one asked for and so
    /// assumes logical order.
    fn check_right_to_left_tabs(text: &str, shaped: &ShapedLine, rtl_line: bool) {
        let glyphs: Vec<_> = shaped.runs.iter().flat_map(|run| &run.glyphs).collect();
        let mut indices: Vec<usize> = glyphs.iter().map(|glyph| glyph.index).collect();
        indices.sort_unstable();
        let characters: Vec<usize> = text.char_indices().map(|(index, _)| index).collect();
        assert_eq!(indices, characters, "{text:?}: glyph byte indices");
        assert!(
            glyphs
                .windows(2)
                .all(|pair| pair[0].position.x <= pair[1].position.x),
            "{text:?}: glyphs not in visual order"
        );
        for glyph in &glyphs {
            assert_eq!(
                shaped.index_for_x(glyph.position.x + px(0.01)),
                Some(glyph.index),
                "{text:?}: hit test at the glyph for byte {}",
                glyph.index
            );
        }
        if rtl_line {
            assert!(
                glyphs.windows(2).all(|pair| pair[0].index > pair[1].index),
                "{text:?}: a right-to-left line should run backwards in typing order, got {:?}",
                glyphs.iter().map(|glyph| glyph.index).collect::<Vec<_>>()
            );
        }
    }

    /// DirectWrite hands a right-to-left glyph run over in logical order, advancing
    /// leftward from the run's right edge. Its glyphs must land at their visual x (the
    /// first letter typed rightmost) and come out left to right, as on cosmic-text and
    /// CoreText, or Hebrew and Arabic words read backwards.
    #[test]
    fn right_to_left_runs_are_placed_in_visual_order() -> Result<()> {
        let platform_text_system = Arc::new(DirectWriteTextSystem::new()?);
        let text_system = WindowTextSystem::new(Arc::new(TextSystem::new(platform_text_system)));
        let font = Font {
            family: "Segoe UI".into(),
            ..Default::default()
        };
        let font_size = px(16.0);
        let is_hebrew = |character: char| ('\u{0590}'..='\u{05FF}').contains(&character);
        for text in ["שלום", "אבג דהו", "abc שלום def", "שלום world"] {
            let runs = [TextRun {
                len: text.len(),
                font: font.clone(),
                ..Default::default()
            }];
            let shaped = text_system.shape_line(text.into(), font_size, &runs, None);
            let glyphs: Vec<_> = shaped.runs.iter().flat_map(|run| &run.glyphs).collect();
            assert!(
                glyphs
                    .windows(2)
                    .all(|pair| pair[0].position.x <= pair[1].position.x),
                "{text:?}: glyphs not in visual order"
            );
            assert!(
                glyphs.iter().all(|glyph| glyph.position.x >= px(-0.001)
                    && glyph.position.x <= shaped.width + px(0.001)),
                "{text:?}: glyph outside the line"
            );
            let x_of = |index: usize| {
                glyphs
                    .iter()
                    .find(|glyph| glyph.index == index)
                    .map(|glyph| glyph.position.x)
            };
            let hebrew: Vec<usize> = text
                .char_indices()
                .filter(|&(_, character)| is_hebrew(character))
                .map(|(index, _)| index)
                .collect();
            for pair in hebrew.windows(2) {
                let (Some(first), Some(next)) = (x_of(pair[0]), x_of(pair[1])) else {
                    panic!("{text:?}: no glyph for a Hebrew letter");
                };
                assert!(
                    first > next,
                    "{text:?}: letter at byte {} should sit right of byte {}",
                    pair[0],
                    pair[1]
                );
            }
        }
        Ok(())
    }

    /// A line whose first strong character is right to left reads right to left, as on
    /// cosmic-text and CoreText: the space typed after a Hebrew word sits at its left end
    /// instead of pushing the word leftward.
    #[test]
    fn right_to_left_lines_keep_trailing_spaces_at_the_left() -> Result<()> {
        let platform_text_system = Arc::new(DirectWriteTextSystem::new()?);
        let text_system = WindowTextSystem::new(Arc::new(TextSystem::new(platform_text_system)));
        let font = Font {
            family: "Segoe UI".into(),
            ..Default::default()
        };
        let font_size = px(16.0);
        for text in ["שלום ", "שלום  ", "אבג דהו ", "123 שלום "] {
            let runs = [TextRun {
                len: text.len(),
                font: font.clone(),
                ..Default::default()
            }];
            let shaped = text_system.shape_line(text.into(), font_size, &runs, None);
            let glyphs: Vec<_> = shaped.runs.iter().flat_map(|run| &run.glyphs).collect();
            let last_space = text.trim_end().len();
            let Some(space) = glyphs.iter().find(|glyph| glyph.index == last_space) else {
                panic!("{text:?}: no glyph for the trailing space");
            };
            for glyph in glyphs.iter().filter(|glyph| glyph.index < last_space) {
                assert!(
                    space.position.x < glyph.position.x,
                    "{text:?}: trailing space at {:?} should sit left of byte {} at {:?}",
                    space.position.x,
                    glyph.index,
                    glyph.position.x
                );
            }
            assert!(
                glyphs
                    .windows(2)
                    .all(|pair| pair[0].position.x <= pair[1].position.x),
                "{text:?}: glyphs not in visual order"
            );
        }
        Ok(())
    }

    #[test]
    fn tab_stops_use_the_initial_font() -> Result<()> {
        let platform_text_system = Arc::new(DirectWriteTextSystem::new()?);
        let text_system = WindowTextSystem::new(Arc::new(TextSystem::new(platform_text_system)));
        for (initial_family, other_family) in [("Consolas", "Segoe UI"), ("Segoe UI", "Consolas")] {
            let initial_font = Font {
                family: initial_family.into(),
                ..Default::default()
            };
            let other_font = Font {
                family: other_family.into(),
                ..Default::default()
            };
            for font_size in [px(12.0), px(24.0)] {
                let tab_interval = text_system
                    .shape_line(
                        "    ".into(),
                        font_size,
                        &[TextRun {
                            len: 4,
                            font: initial_font.clone(),
                            ..Default::default()
                        }],
                        None,
                    )
                    .width;
                let letter_width = text_system
                    .shape_line(
                        "b".into(),
                        font_size,
                        &[TextRun {
                            len: 1,
                            font: other_font.clone(),
                            ..Default::default()
                        }],
                        None,
                    )
                    .width;
                for text in ["\t\tb\t", "\t\u{2028}\tb\t", "\t\u{2029}\tb\t"] {
                    let shaped = text_system.shape_line(
                        text.into(),
                        font_size,
                        &[
                            TextRun {
                                len: 1,
                                font: initial_font.clone(),
                                ..Default::default()
                            },
                            TextRun {
                                len: text.len() - 1,
                                font: other_font.clone(),
                                ..Default::default()
                            },
                        ],
                        None,
                    );
                    let second_tab = text.len() - 3;
                    assert!((shaped.x_for_index(second_tab) - tab_interval).abs() < px(0.001));
                    assert!(
                        (shaped.x_for_index(second_tab + 1) - tab_interval * 2.0).abs() < px(0.001)
                    );
                    assert!(
                        (shaped.x_for_index(second_tab + 2) - (tab_interval * 2.0 + letter_width))
                            .abs()
                            < px(0.001)
                    );
                    assert!((shaped.width - tab_interval * 3.0).abs() < px(0.001));
                }
            }
        }
        Ok(())
    }

    #[test]
    fn unicode_line_separators_preserve_shaped_line_cursor() -> Result<()> {
        check_unicode_separator_cursor('\u{2028}')
    }

    #[test]
    fn unicode_paragraph_separators_preserve_shaped_line_cursor() -> Result<()> {
        check_unicode_separator_cursor('\u{2029}')
    }

    fn check_unicode_separator_cursor(separator: char) -> Result<()> {
        let platform_text_system = Arc::new(DirectWriteTextSystem::new()?);
        let font = Font {
            family: "Segoe UI".into(),
            ..Default::default()
        };
        platform_text_system.font_id(&font)?;
        let text_system = WindowTextSystem::new(Arc::new(TextSystem::new(platform_text_system)));

        let separated_letters = ["a", "b", "c", "d", "e", "f"].join(&separator.to_string());
        for text in [
            separated_letters,
            format!("{separator}ab{separator}{separator}cd{separator}"),
            format!("{separator}{separator}{separator}{separator}{separator}"),
            format!("é{separator}𐐀{separator}z"),
        ] {
            for multiple_fonts in [false, true] {
                let mut runs = vec![TextRun {
                    len: text.len(),
                    font: font.clone(),
                    ..Default::default()
                }];
                if multiple_fonts {
                    let first_len = text.chars().next().map_or(0, char::len_utf8);
                    runs[0].len = first_len;
                    let mut bold_font = font.clone();
                    bold_font.weight = FontWeight::BOLD;
                    runs.push(TextRun {
                        len: text.len() - first_len,
                        font: bold_font,
                        ..Default::default()
                    });
                }
                let shaped = text_system.shape_line(text.clone().into(), px(14.0), &runs, None);
                let mut reference_runs = runs.clone();
                let mut offset = 0;
                for run in &mut reference_runs {
                    let end = offset + run.len;
                    run.len = text[offset..end]
                        .chars()
                        .filter(|character| *character != separator)
                        .map(char::len_utf8)
                        .sum();
                    offset = end;
                }
                let reference_text: String = text
                    .chars()
                    .filter(|character| *character != separator)
                    .collect();
                let reference =
                    text_system.shape_line(reference_text.into(), px(14.0), &reference_runs, None);
                assert!(
                    (shaped.width - reference.width).abs() < px(0.001),
                    "{text:?}, multiple_fonts={multiple_fonts}"
                );

                let visible_glyphs: Vec<_> = shaped
                    .runs
                    .iter()
                    .flat_map(|run| run.glyphs.iter().map(|glyph| (run.font_id, glyph)))
                    .filter(|(_, glyph)| !text[glyph.index..].starts_with(separator))
                    .collect();
                let reference_glyphs: Vec<_> = reference
                    .runs
                    .iter()
                    .flat_map(|run| run.glyphs.iter().map(|glyph| (run.font_id, glyph)))
                    .collect();
                assert_eq!(visible_glyphs.len(), reference_glyphs.len(), "{text:?}");
                for ((actual_font, actual), (expected_font, expected)) in
                    visible_glyphs.into_iter().zip(reference_glyphs)
                {
                    assert_eq!(actual_font, expected_font, "{text:?}");
                    assert_eq!(actual.id, expected.id, "{text:?}");
                    assert!((actual.position.x - expected.position.x).abs() < px(0.001));
                    assert!((actual.position.y - expected.position.y).abs() < px(0.001));
                    let reference_index: usize = text[..actual.index]
                        .chars()
                        .filter(|character| *character != separator)
                        .map(char::len_utf8)
                        .sum();
                    assert_eq!(reference_index, expected.index, "{text:?}");
                }

                let mut cursor = shaped.cursor();
                for (index, character) in text.char_indices() {
                    let piece = cursor.take_until(index + character.len_utf8());
                    assert_eq!(piece.text.as_ref(), character.to_string());
                    assert_eq!(piece.len(), character.len_utf8());
                    if character == separator {
                        assert_eq!(piece.width, px(0.0));
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn test_cluster_map() {
        let mut scratch = Vec::new();
        assert_eq!(glyph_utf16_start_indices(&[0], 1, &mut scratch), [0]);
        assert_eq!(
            glyph_utf16_start_indices(&[0, 1, 2], 3, &mut scratch),
            [0, 1, 2]
        );
        // 👨‍👩‍👧‍👦👩‍💻
        let cluster_map = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 4, 4, 4, 4];
        assert_eq!(
            glyph_utf16_start_indices(&cluster_map, 5, &mut scratch),
            [0, 0, 0, 0, 11]
        );
        // 👩‍💻
        let allocation = scratch.as_ptr();
        assert_eq!(
            glyph_utf16_start_indices(&[0, 0, 0, 0, 0], 1, &mut scratch),
            [0]
        );
        assert_eq!(scratch.as_ptr(), allocation);
    }

    #[test]
    fn splitting_an_rtl_run_preserves_visual_order() -> Result<()> {
        let system = DirectWriteTextSystem::new()?;
        let font_id = system.font_id(&Font {
            family: "Segoe UI".into(),
            ..Default::default()
        })?;
        let text = "aאבb";
        for lengths in [&[text.len()][..], &["aא".len(), "בb".len()]] {
            let runs: Vec<_> = lengths
                .iter()
                .map(|&len| FontRun { len, font_id })
                .collect();
            let layout = system.layout_line(text, px(16.), &runs);
            let glyphs: Vec<_> = layout.runs.iter().flat_map(|run| &run.glyphs).collect();
            assert_eq!(
                glyphs.iter().map(|glyph| glyph.index).collect::<Vec<_>>(),
                [0, 3, 1, 5],
                "font run lengths: {lengths:?}"
            );
            let x = (glyphs[2].position.x + glyphs[3].position.x) * 0.5;
            assert_eq!(layout.index_for_x(x), Some(1));
        }
        Ok(())
    }

    #[test]
    fn current_arabic_combining_mark_offset() -> Result<()> {
        let system = DirectWriteTextSystem::new()?;
        let font_id = system.font_id(&Font {
            family: "Times New Roman".into(),
            ..Default::default()
        })?;
        let shape = |text: &str| {
            system.layout_line(
                text,
                px(16.),
                &[FontRun {
                    font_id,
                    len: text.len(),
                }],
            )
        };
        let base = shape("\u{0621}");
        let base_id = base
            .runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .next()
            .ok_or_else(|| anyhow::anyhow!("missing hamza glyph"))?
            .id;
        let cluster = shape("\u{0621}\u{0654}");
        let mut glyphs = cluster.runs.iter().flat_map(|run| &run.glyphs);
        let (Some(first), Some(second), None) = (glyphs.next(), glyphs.next(), glyphs.next())
        else {
            anyhow::bail!("expected a base glyph and a combining mark");
        };
        let (base, mark) = if first.id == base_id {
            (first, second)
        } else {
            (second, first)
        };
        assert_eq!(base.id, base_id);
        assert_ne!(mark.id, base_id);
        let offset = mark.position.x - base.position.x;
        // This records the current, incorrect placement. Once fixed, expect
        // 1.0625 DIPs, the offset DirectWrite's ComputeGlyphOrigins reports.
        assert!(
            (offset - px(4.375)).abs() < px(0.1),
            "mark offset: {offset:?}"
        );
        Ok(())
    }

    #[test]
    fn rtl_runs_are_laid_out_in_visual_order() -> Result<()> {
        let platform_text_system = DirectWriteTextSystem::new()?;
        let font_id = platform_text_system.font_id(&Font {
            family: "Segoe UI".into(),
            ..Default::default()
        })?;
        let font_size = px(16.0);
        let tab_interval = platform_text_system
            .layout_line("    ", font_size, &[FontRun { font_id, len: 4 }])
            .width;
        // Each case lists the logical character positions in left-to-right visual
        // order.
        // QUILL: a line takes its base direction from its first strong character
        // (UAX #9 P2/P3, matching CoreText, cosmic-text, and `crates/text-conformance`),
        // so `"שלום abc"` has an RTL base direction (`"abc"` on the left, `"שלום"` on
        // the right) rather than upstream's fixed LTR base direction.
        for (text, visual_char_order) in [
            ("abc", vec![0, 1, 2]),
            ("שלום", vec![3, 2, 1, 0]),
            ("ab שלום cd", vec![0, 1, 2, 6, 5, 4, 3, 7, 8, 9]),
            ("שלום abc", vec![5, 6, 7, 4, 3, 2, 1, 0]),
            ("aאבb", vec![0, 2, 1, 3]),
            ("a\tאב\tb", vec![0, 1, 3, 2, 4, 5]),
        ] {
            let layout = platform_text_system.layout_line(
                text,
                font_size,
                &[FontRun {
                    len: text.len(),
                    font_id,
                }],
            );
            let glyphs = layout.runs.iter().flat_map(|run| &run.glyphs);
            let positions = glyphs.clone().map(|glyph| glyph.position.x);
            assert!(
                positions.clone().is_sorted(),
                "{text:?}: glyph x positions are not ascending: {:?}",
                positions.collect::<Vec<_>>()
            );

            let char_starts = text.char_indices().map(|(ix, _)| ix).collect::<Vec<_>>();
            let mut visual_indices = glyphs
                .map(|glyph| char_starts.binary_search(&glyph.index).unwrap())
                .collect::<Vec<_>>();
            visual_indices.dedup();
            assert_eq!(visual_indices, visual_char_order, "{text:?}");

            // QUILL: a mixed-direction line is shaped run by run (`layout_bidi_runs`),
            // so a tab in a later run counts its stop from that run's start rather than
            // the whole line's origin (same rule as `tabs_preserve_native_advances_and_cursor`).
            let mixed_direction_tabs = text.contains('\t')
                && text.contains(is_right_to_left)
                && text
                    .chars()
                    .any(|character| character.is_ascii_alphabetic());
            if !mixed_direction_tabs {
                let mut native_metrics = DWRITE_TEXT_METRICS::default();
                unsafe {
                    let state = platform_text_system.state.read();
                    let font = &state.fonts[font_id.0];
                    let format = platform_text_system.components.factory.CreateTextFormat(
                        &font.font_family_h,
                        &font.font_collection,
                        font.font_face.GetWeight(),
                        font.font_face.GetStyle(),
                        DWRITE_FONT_STRETCH_NORMAL,
                        font_size.as_f32(),
                        &platform_text_system.components.locale,
                    )?;
                    format.SetIncrementalTabStop(tab_interval.as_f32())?;
                    platform_text_system
                        .components
                        .factory
                        .CreateTextLayout(
                            &text.encode_utf16().collect::<Vec<_>>(),
                            &format,
                            f32::INFINITY,
                            f32::INFINITY,
                        )?
                        .GetMetrics(&mut native_metrics)?;
                }
                assert!(
                    (layout.width - px(native_metrics.widthIncludingTrailingWhitespace)).abs()
                        < px(0.001),
                    "{text:?}: width {:?} != native {}",
                    layout.width,
                    native_metrics.widthIncludingTrailingWhitespace
                );
            }
        }
        Ok(())
    }

    #[test]
    fn test_cluster_map_handles_rtl_clusters() {
        let mut scratch = Vec::new();
        assert_eq!(
            glyph_utf16_start_indices(&[4, 3, 2, 1, 0], 5, &mut scratch),
            [4, 3, 2, 1, 0]
        );
        assert_eq!(
            glyph_utf16_start_indices(&[2, 2, 0], 3, &mut scratch),
            [2, 2, 0]
        );
    }

    #[test]
    fn test_string_index_converter_handles_descending_utf16_indices() {
        let text = "a😀ب";
        let mut converter = StringIndexConverter::default();
        converter.reset(text);
        assert_eq!(converter.utf8_ix_for_utf16_ix(4), text.len());
        assert_eq!(converter.utf8_ix_for_utf16_ix(3), "a😀".len());
        assert_eq!(converter.utf8_ix_for_utf16_ix(2), "a😀".len());
        assert_eq!(converter.utf8_ix_for_utf16_ix(1), "a".len());
        assert_eq!(converter.utf8_ix_for_utf16_ix(99), text.len());

        let capacity = converter.utf16_to_utf8.capacity();
        converter.reset("abc");
        assert_eq!(converter.utf8_ix_for_utf16_ix(2), 2);
        assert_eq!(converter.utf8_ix_for_utf16_ix(1), 1);
        assert_eq!(converter.utf8_ix_for_utf16_ix(99), 3);
        converter.reset("é");
        assert_eq!(converter.utf8_ix_for_utf16_ix(1), 2);
        assert_eq!(converter.utf16_to_utf8.capacity(), capacity);
    }
}
