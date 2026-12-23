//! Flags on Windows (docs/decisions/windows-flags.md): Windows' emoji font has
//! no country or region flags, so DirectWrite alone shows two letters. Every
//! flag in Quill's emoji list must shape to one color glyph, and the input
//! must edit it as one character.

#![cfg(target_os = "windows")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use gpui::{
    AnyWindowHandle, App, AppContext as _, Context, DevicePixels, Entity, EntityInputHandler, Font,
    FontRun, FontStyle, FontWeight, HeadlessAppContext, IntoElement, Keystroke, LineLayout,
    MouseButton, MouseDownEvent, MouseUpEvent, ParentElement, PlatformInput, PlatformTextSystem,
    Render, RenderGlyphParams, Styled, Window, div, font, point, px, size,
};
use gpui_base::input::InputState;

const SIZE: f32 = 32.;

fn flags() -> Vec<(&'static str, &'static str)> {
    include_str!("../../../assets/emoji/emoji-17.tsv")
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let (group, emoji, name) = (fields.next()?, fields.next()?, fields.next()?);
            (group == "Flags" && name.starts_with("flag: ")).then_some((emoji, name))
        })
        .collect()
}

fn lay_out(system: &dyn PlatformTextSystem, family: &'static str, text: &str) -> LineLayout {
    let font_id = system.font_id(&font(family)).unwrap();
    system.layout_line(
        text,
        px(SIZE),
        &[FontRun {
            len: text.len(),
            font_id,
        }],
    )
}

/// Whether the one glyph of `layout` paints pixels that are neither gray nor
/// black: a color glyph, not two letters drawn in the text color.
fn paints_color(system: &dyn PlatformTextSystem, layout: &LineLayout) -> bool {
    let run = &layout.runs[0];
    let glyph = &run.glyphs[0];
    let params = RenderGlyphParams {
        font_id: run.font_id,
        glyph_id: glyph.id,
        font_size: px(SIZE),
        subpixel_variant: point(0, 0),
        scale_factor: 1.,
        is_emoji: glyph.is_emoji,
        subpixel_rendering: false,
        dilation: 0,
    };
    let bounds = system.glyph_raster_bounds(&params).unwrap();
    assert!(bounds.size.width > DevicePixels(0));
    let (_, pixels) = system.rasterize_glyph(&params, bounds).unwrap();
    pixels.chunks_exact(4).any(|pixel| {
        let (low, high) = (
            pixel[0].min(pixel[1]).min(pixel[2]),
            pixel[0].max(pixel[1]).max(pixel[2]),
        );
        pixel[3] > 200 && high - low > 60
    })
}

#[test]
fn every_flag_is_one_color_glyph() {
    let system = gpui_platform_windows::shaping_text_system().unwrap();
    let mut wrong = Vec::new();
    for (flag, name) in flags() {
        let layout = lay_out(system.as_ref(), "Segoe UI", flag);
        let glyphs: Vec<_> = layout.runs.iter().flat_map(|run| &run.glyphs).collect();
        if glyphs.len() != 1 || !glyphs[0].is_emoji {
            wrong.push(format!("{name}: {} glyphs", glyphs.len()));
        } else if !paints_color(system.as_ref(), &layout) {
            wrong.push(format!("{name}: no color"));
        }
    }
    assert!(wrong.is_empty(), "{} flags: {wrong:?}", wrong.len());
}

/// Every font Quill draws text in, and both directions of text.
#[test]
fn flags_stay_one_glyph_among_other_text() {
    let system = gpui_platform_windows::shaping_text_system().unwrap();
    for family in ["Segoe UI", "Consolas", "Segoe UI Emoji", "Arial"] {
        for text in ["a🇦🇱🇦🇴🇦🇶b", "שלום 🇦🇱🇦🇴🇦🇶 שלום"] {
            let layout = lay_out(system.as_ref(), family, text);
            let glyphs: Vec<_> = layout.runs.iter().flat_map(|run| &run.glyphs).collect();
            for flag in ["🇦🇱", "🇦🇴", "🇦🇶"] {
                let start = text.find(flag).unwrap();
                let within: Vec<_> = glyphs
                    .iter()
                    .filter(|glyph| (start..start + flag.len()).contains(&glyph.index))
                    .collect();
                assert!(
                    within.len() == 1 && within[0].is_emoji,
                    "{family} {text:?} {flag}: {} glyphs",
                    within.len()
                );
            }
        }
    }
}

const ENGLAND: &str = "\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}";
const SCOTLAND: &str = "\u{1F3F4}\u{E0067}\u{E0062}\u{E0073}\u{E0063}\u{E0074}\u{E007F}";

/// The black flag subdivision flags are made of has no direction of its own, so
/// in Hebrew or Arabic the first of two stands on the right; whatever the text
/// system shapes in its place must not change that.
#[test]
fn subdivision_flags_keep_their_order_in_right_to_left_text() {
    let system = gpui_platform_windows::shaping_text_system().unwrap();
    for (before, between, after, right_to_left) in [
        ("שלום ", "", " שלום", true),
        ("שלום ", " ", " שלום", true),
        ("مرحبا ", "", " مرحبا", true),
        ("hello ", "", " hello", false),
    ] {
        let text = format!("{before}{ENGLAND}{between}{SCOTLAND}{after}");
        let layout = lay_out(system.as_ref(), "Segoe UI", &text);
        let x = |flag: &str| {
            let start = text.find(flag).unwrap();
            let glyphs: Vec<_> = layout
                .runs
                .iter()
                .flat_map(|run| &run.glyphs)
                .filter(|glyph| {
                    glyph.is_emoji && (start..start + flag.len()).contains(&glyph.index)
                })
                .collect();
            assert_eq!(glyphs.len(), 1, "{text:?} {flag}");
            f32::from(glyphs[0].position.x)
        };
        let (england, scotland) = (x(ENGLAND), x(SCOTLAND));
        assert_eq!(
            england > scotland,
            right_to_left,
            "{text:?}: England at {england}, Scotland at {scotland}"
        );
    }
}

/// The width of `flag` in `font` and the picture of its one glyph.
fn picture(system: &dyn PlatformTextSystem, font: &Font, flag: &str) -> (f32, Vec<u8>) {
    let font_id = system.font_id(font).unwrap();
    let layout = system.layout_line(
        flag,
        px(SIZE),
        &[FontRun {
            len: flag.len(),
            font_id,
        }],
    );
    let run = &layout.runs[0];
    let params = RenderGlyphParams {
        font_id: run.font_id,
        glyph_id: run.glyphs[0].id,
        font_size: px(SIZE),
        subpixel_variant: point(0, 0),
        scale_factor: 1.,
        is_emoji: run.glyphs[0].is_emoji,
        subpixel_rendering: false,
        dilation: 0,
    };
    let bounds = system.glyph_raster_bounds(&params).unwrap();
    let (_, pixels) = system.rasterize_glyph(&params, bounds).unwrap();
    (f32::from(layout.width), pixels)
}

/// A flag in `styled` text must look as it does in regular text.
fn assert_flags_unchanged_by(styled: &Font) {
    let system = gpui_platform_windows::shaping_text_system().unwrap();
    for flag in ["🇦🇱", ENGLAND] {
        let plain = picture(system.as_ref(), &font("Segoe UI"), flag);
        let drawn = picture(system.as_ref(), styled, flag);
        assert!(
            drawn == plain,
            "{flag} is {} wide and {} bytes, regular text has {} and {}",
            drawn.0,
            drawn.1.len(),
            plain.0,
            plain.1.len()
        );
    }
}

#[test]
fn bold_text_does_not_thicken_a_flag() {
    for weight in [FontWeight::SEMIBOLD, FontWeight::BOLD] {
        assert_flags_unchanged_by(&Font {
            weight,
            ..font("Segoe UI")
        });
    }
}

#[test]
fn italic_text_does_not_slant_a_flag() {
    assert_flags_unchanged_by(&Font {
        style: FontStyle::Italic,
        ..font("Segoe UI")
    });
}

struct Field(Entity<InputState>);

impl Render for Field {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w_full().text_size(px(SIZE)).child(self.0.clone())
    }
}

/// An input in a headless window laid out with the real text system.
struct Harness {
    app: HeadlessAppContext,
    window: AnyWindowHandle,
    input: Entity<InputState>,
}

impl Harness {
    fn new() -> Self {
        let system = gpui_platform_windows::shaping_text_system().unwrap();
        let mut app = HeadlessAppContext::new(system);
        app.update(gpui_base::init);
        let mut input = None;
        let window = app
            .open_window(size(px(600.), px(200.)), |window, cx| {
                let state = cx.new(|cx| InputState::new(window, cx));
                input = Some(state.clone());
                cx.new(|_| Field(state))
            })
            .unwrap()
            .into();
        Self {
            app,
            window,
            input: input.unwrap(),
        }
    }

    fn update<R>(&mut self, f: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        self.app
            .update_window(self.window, |_, window, cx| f(window, cx))
            .unwrap()
    }

    fn draw(&mut self) {
        self.app.run_until_parked();
        self.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }

    fn set(&mut self, text: &'static str) {
        let input = self.input.clone();
        self.update(|window, cx| {
            input.update(cx, |input, cx| {
                input.set_value(text, window, cx);
                input.focus(window, cx);
            })
        });
        self.draw();
    }

    fn keys(&mut self, keys: &'static str) {
        for key in keys.split(' ') {
            let key = Keystroke::parse(key).unwrap();
            self.update(|window, cx| window.dispatch_keystroke(key, cx));
            self.draw();
        }
    }

    fn click(&mut self, x: f32) {
        let input = self.input.clone();
        let position = self.update(|_, cx| point(px(x), input.read(cx).input_bounds().center().y));
        for event in [
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position,
                click_count: 1,
                ..Default::default()
            }),
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position,
                click_count: 1,
                ..Default::default()
            }),
        ] {
            self.update(|window, cx| window.dispatch_event(event, cx));
        }
        self.draw();
    }

    fn value(&mut self) -> String {
        let input = self.input.clone();
        self.update(|_, cx| input.read(cx).value().to_string())
    }

    fn cursor(&mut self) -> usize {
        let input = self.input.clone();
        self.update(|_, cx| input.read(cx).cursor())
    }

    /// The caret's x before the byte offset `at` of the field's text.
    fn caret_x(&mut self, at: usize) -> f32 {
        let input = self.input.clone();
        self.update(|window, cx| {
            input.update(cx, |input, cx| {
                let utf16 = input.value()[..at].encode_utf16().count();
                let area = input.input_bounds();
                let bounds = input
                    .bounds_for_range(utf16..utf16, area, window, cx)
                    .unwrap();
                f32::from(bounds.origin.x)
            })
        })
    }
}

#[test]
fn the_input_edits_a_flag_as_one_character() {
    let mut field = Harness::new();

    // A flag is as wide as any other emoji, not as two letters.
    field.set("x😀y");
    let emoji = field.caret_x(5) - field.caret_x(1);
    field.set("x🇦🇱y");
    let (before, after) = (field.caret_x(1), field.caret_x(9));
    assert!(
        after - before < emoji * 1.3,
        "flag {} wide, emoji {emoji}",
        after - before
    );

    // The caret steps over the whole flag, and a click inside lands beside it.
    field.keys("home right");
    assert_eq!(field.cursor(), 1);
    field.keys("right");
    assert_eq!(field.cursor(), 9);
    for share in [0.2, 0.45, 0.55, 0.8] {
        field.click(before + (after - before) * share);
        let want = if share < 0.5 { 1 } else { 9 };
        assert_eq!(field.cursor(), want, "clicked {share} into the flag");
    }

    // A subdivision flag is seven code points; what follows it keeps its place.
    let england = "\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}";
    let end = 1 + england.len();
    field.set("x\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}yz");
    let (start, stop, next) = (field.caret_x(1), field.caret_x(end), field.caret_x(end + 1));
    assert!(
        stop - start > emoji * 0.6 && stop - start < emoji * 1.3 && next > stop,
        "England from {start} to {stop}, then {next}; emoji {emoji}"
    );
    field.click(start + (stop - start) * 0.8);
    assert_eq!(field.cursor(), end);
    field.click(next);
    assert_eq!(field.cursor(), end + 1);
    field.keys("home right right");
    assert_eq!(field.cursor(), end);
    field.keys("backspace");
    assert_eq!(field.value(), "xyz");
    field.set("x🇦🇱y");

    // Selection, copy, backspace and paste keep the flag whole.
    field.keys("home right shift-right ctrl-c");
    let copied = field
        .update(|_, cx| cx.read_from_clipboard())
        .and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("🇦🇱"));
    field.keys("end left backspace");
    assert_eq!(field.value(), "xy");
    field.keys("ctrl-v");
    assert_eq!(field.value(), "x🇦🇱y");
}
