//! Everything drawn inside your own messages can be seen on the fill the
//! bubble really has, for every built-in theme and accent color and for
//! chat themes' solid and gradient fills.

use crate::ui::app::QuillApp;
use crate::ui::bubble_ink::{MARK_MIN, over};
use crate::ui::bubble_theme::OutgoingFill;
use crate::ui::chat_palette::{
    ChatPalette, on_bubble, outgoing_action_color, outgoing_ink, with_palette,
};
use crate::ui::keybindings::bind_keys;
use crate::ui::message_media::{bubble_accent, call_colors, disc_colors};
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::{App, AppContext, Entity, Hsla, Rgba, TestAppContext, VisualTestContext, px, size};
use quill::app_theme::{BuiltinTheme, ThemeId};
use quill::telegram::envelope::{BackgroundFill, ThemeSettings};
use quill::theme_colorize::{MIN_ACCEPTABLE_CONTRAST, contrast};

/// The unplayed waveform and the seek track are faded on purpose; they
/// only have to be told apart from the fill (tdesktop `kMinAcceptableContrast`).
const FADED_MIN: f64 = MIN_ACCEPTABLE_CONTRAST;
/// The scrubber's track opacities (`message_media::scrubber`).
const UNPLAYED: [f32; 2] = [0.35, 0.25];

fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-chats");
    let handle = cx.open_window(size(px(1100.), px(700.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app");
    let vcx = VisualTestContext::from_window(handle.into(), cx);
    (app, vcx)
}

fn rgb_alpha(color: impl Into<Rgba>) -> (u32, f32) {
    let color: Rgba = color.into();
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u32;
    (
        (byte(color.r) << 16) | (byte(color.g) << 8) | byte(color.b),
        color.a,
    )
}

/// What `color` looks like on `behind`.
fn on(color: Hsla, behind: u32) -> u32 {
    let (rgb, alpha) = rgb_alpha(color);
    over(rgb, alpha, behind)
}

/// The colors an outgoing row draws with, inside the row's palette scope.
struct Drawn {
    accent: Hsla,
    disc: Hsla,
    on_disc: Hsla,
    wash: Hsla,
    /// Links in the message text (`chat_theme::accent_info`), recolored by
    /// a theme rather than inked here.
    link: Option<Hsla>,
    /// Tokens drawn straight on the fill: a missed call's arrow, a to-do
    /// list's grey captions and "Add a task".
    tokens: Vec<(&'static str, Hsla)>,
}

fn drawn(palette: Option<ChatPalette>, cx: &App) -> Drawn {
    with_palette(palette, true, || {
        let (disc, on_disc) = disc_colors(true, cx);
        Drawn {
            accent: bubble_accent(true, cx),
            disc,
            on_disc,
            wash: outgoing_ink().wash,
            link: palette
                .is_some_and(|p| p.fills_bubbles())
                .then(|| crate::ui::chat_theme::accent_info().into()),
            tokens: if palette.is_some_and(|p| p.fills_bubbles()) {
                use crate::ui::chat_theme::{accent, danger_soft, text_muted};
                vec![
                    ("missed call arrow", on_bubble(danger_soft()).into()),
                    ("grey caption", on_bubble(text_muted()).into()),
                    ("add a task", on_bubble(accent()).into()),
                ]
            } else {
                Vec::new()
            },
        }
    })
}

/// Every way `drawn` is hard to see on the fill's `stops`, with `text` the
/// bubble's text color.
fn hidden(name: &str, drawn: &Drawn, text: Hsla, stops: &[u32]) -> Vec<String> {
    let mut failures = Vec::new();
    for &fill in stops {
        let disc = on(drawn.disc, fill);
        let wash = on(drawn.wash, fill);
        let mut marks = vec![
            ("text", on(text, fill), fill, MARK_MIN),
            ("waveform, links", on(drawn.accent, fill), fill, MARK_MIN),
            ("disc icon", on(drawn.on_disc, disc), disc, MARK_MIN),
            ("transcribe icon", on(drawn.accent, wash), wash, MARK_MIN),
        ];
        if let Some(link) = drawn.link {
            marks.push(("text link", on(link, fill), fill, MARK_MIN));
        }
        for &(mark, color) in &drawn.tokens {
            marks.push((mark, on(color, fill), fill, MARK_MIN));
        }
        for alpha in UNPLAYED {
            let faded = on(drawn.accent.opacity(alpha), fill);
            marks.push(("unplayed", faded, fill, FADED_MIN));
        }
        for (mark, color, behind, min) in marks {
            let ratio = contrast(color, behind);
            if ratio < min {
                failures.push(format!(
                    "{name}: {mark} #{color:06x} on #{behind:06x} is {ratio:.2} (needs {min})"
                ));
            }
        }
    }
    failures
}

#[gpui_kit::test]
fn controls_show_on_every_built_in_theme_and_accent(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let mut failures = Vec::new();
    app.update_in(&mut vcx, |app, _, cx| {
        for theme in BuiltinTheme::ALL {
            let accents = std::iter::once(None).chain(theme.accent_choices().iter().map(Some));
            for accent in accents {
                app.appearance = quill::settings::AppearancePrefs {
                    theme: if theme.is_dark() {
                        quill::settings::ThemeChoice::Dark
                    } else {
                        quill::settings::ThemeChoice::Light
                    },
                    auto_night: quill::settings::AutoNight::Off,
                    day_theme: ThemeId::Builtin(theme),
                    night_theme: ThemeId::Builtin(theme),
                    ..Default::default()
                };
                if let Some(accent) = accent {
                    app.appearance
                        .theme_accents
                        .insert(theme.id().into(), *accent);
                }
                app.preferences.appearance_applied = None;
                app.apply_appearance(cx);
                let look = app.bubble_look(cx);
                let chat = app.chat_look(app.open_chat_id().map(|c| c.0), cx);
                let palette = app.history_palette(&chat, cx);
                let stops = look.out_fill.map_or_else(
                    || vec![rgb_alpha(with_palette(palette, true, || look.outgoing_fill())).0],
                    |fill| fill.colors().to_vec(),
                );
                let text = with_palette(palette, true, || look.outgoing_text());
                let name = format!("{theme:?} {accent:06x?}");
                failures.extend(hidden(&name, &drawn(palette, cx), text, &stops));
            }
        }
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Chat (emoji) themes: name, night, outgoing fill, outgoing accent. The
/// first is the reporter's case, a light green bubble in light mode.
fn chat_themes() -> Vec<(&'static str, bool, Vec<u32>, Option<u32>)> {
    vec![
        ("light green", false, vec![0xeffdde], Some(0x45a32d)),
        ("light green, no accent", false, vec![0xeffdde], None),
        ("white", false, vec![0xffffff], Some(0xfefefe)),
        ("light blue", false, vec![0xdef1fd], Some(0x168acd)),
        ("light pink", false, vec![0xffd6ec], Some(0xe0569b)),
        ("light yellow", false, vec![0xfff4c2], None),
        (
            "light gradient",
            false,
            vec![0xfff0c2, 0xffd6ec, 0xd9e6ff, 0xd8f5d0],
            Some(0xc7508b),
        ),
        ("mid blue", false, vec![0x5ca7d4], None),
        ("mid gradient", false, vec![0x6fb5e8, 0x9d8ee6], None),
        ("dark purple", true, vec![0x5b2a86], Some(0xb98cff)),
        ("dark gradient", true, vec![0x2f215e, 0x7447d0], None),
        ("bright night", true, vec![0xc97bb8, 0x7d8fe0], None),
    ]
}

#[gpui_kit::test]
fn controls_show_on_every_chat_theme_fill(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let mut failures = Vec::new();
    cx.update(|cx| {
        for (name, dark, fill, accent) in chat_themes() {
            crate::ui::chat_theme::set_dark_for_test(dark);
            let settings = ThemeSettings {
                accent_color: accent.unwrap_or(0x40a7e3),
                background: None,
                outgoing_fill: Some(match fill.as_slice() {
                    [one] => BackgroundFill::Solid(*one),
                    many => BackgroundFill::Freeform(many.to_vec()),
                }),
                outgoing_accent_color: accent,
            };
            let base = crate::ui::chat_theme::base_accent_hex();
            let palette = ChatPalette::build(Some(&settings), None, dark, base, None);
            let text = OutgoingFill::from_theme(&settings, dark).text();
            failures.extend(hidden(name, &drawn(palette, cx), text, &fill));
        }
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The accent bubble and incoming bubbles keep their colors: white on a
/// translucent white disc, and the theme primary.
#[gpui_kit::test]
fn the_blue_and_incoming_bubbles_are_unchanged(cx: &mut TestAppContext) {
    use gpui_kit::component::theme::ActiveTheme;
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        for dark in [false, true] {
            crate::ui::chat_theme::set_dark_for_test(dark);
            let white = gpui_kit::white();
            let ours = drawn(None, cx);
            assert_eq!(ours.accent, white);
            assert_eq!(ours.on_disc, white);
            assert_eq!(ours.disc, white.opacity(0.22));
            assert_eq!(ours.wash, white.opacity(0.22));
            assert_eq!(bubble_accent(false, cx), cx.theme().primary);
            assert_eq!(disc_colors(false, cx), (cx.theme().primary, white));
        }
    });
}

/// Classic and Floating, Glass on and off, Compact and Standard fill your
/// bubbles alike, so they get the same controls.
#[gpui_kit::test]
fn layout_density_and_glass_do_not_change_the_fill(cx: &mut TestAppContext) {
    use quill::density::Density;
    use quill::glass::Material;
    use quill::layout_style::LayoutStyle;
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, _, cx| {
        app.appearance.day_theme = ThemeId::Builtin(BuiltinTheme::Classic);
        app.appearance.theme = quill::settings::ThemeChoice::Light;
        app.appearance.auto_night = quill::settings::AutoNight::Off;
        let mut seen = Vec::new();
        for layout in [LayoutStyle::Classic, LayoutStyle::Floating] {
            for density in [Density::Standard, Density::Compact] {
                for material in [Material::Solid, Material::Glass] {
                    app.appearance.layout = layout;
                    app.appearance.density = density;
                    app.appearance.material = material;
                    app.preferences.appearance_applied = None;
                    app.apply_appearance(cx);
                    let chat = app.chat_look(app.open_chat_id().map(|c| c.0), cx);
                    let palette = app.history_palette(&chat, cx);
                    let ink = drawn(palette, cx);
                    seen.push((app.bubble_look(cx).out_fill, ink.accent, ink.disc));
                }
            }
        }
        seen.dedup();
        assert_eq!(seen.len(), 1, "{seen:?}");
    });
}

/// Bubbles off: your controls sit on the wallpaper (else the window), for
/// every built-in theme and accent, on the theme's own background and on
/// light, mid and dark chosen ones.
#[gpui_kit::test]
fn controls_show_on_the_wallpaper_without_bubbles(cx: &mut TestAppContext) {
    use gpui_kit::component::theme::ActiveTheme;
    use quill::settings::WallpaperSource;
    let (app, mut vcx) = new_app(cx);
    let mut failures = Vec::new();
    app.update_in(&mut vcx, |app, _, cx| {
        let chosen = [None, Some(0xffffff), Some(0x6ba587), Some(0x101418)];
        for theme in BuiltinTheme::ALL {
            let accents = std::iter::once(None).chain(theme.accent_choices().iter().map(Some));
            for accent in accents {
                for wallpaper in chosen {
                    app.appearance = quill::settings::AppearancePrefs {
                        theme: if theme.is_dark() {
                            quill::settings::ThemeChoice::Dark
                        } else {
                            quill::settings::ThemeChoice::Light
                        },
                        auto_night: quill::settings::AutoNight::Off,
                        day_theme: ThemeId::Builtin(theme),
                        night_theme: ThemeId::Builtin(theme),
                        bubbles: false,
                        wallpaper: wallpaper.map_or(WallpaperSource::Theme, WallpaperSource::Color),
                        ..Default::default()
                    };
                    if let Some(accent) = accent {
                        app.appearance
                            .theme_accents
                            .insert(theme.id().into(), *accent);
                    }
                    app.preferences.appearance_applied = None;
                    app.apply_appearance(cx);
                    let chat = app.chat_look(app.open_chat_id().map(|c| c.0), cx);
                    let palette = app.history_palette(&chat, cx);
                    let background = rgb_alpha(cx.theme().background).0;
                    let stops = chat
                        .wallpaper
                        .as_ref()
                        .and_then(|w| w.colors())
                        .unwrap_or_else(|| vec![background]);
                    if let Some(color) = wallpaper {
                        assert_eq!(stops, [color]);
                    }
                    let look = app.bubble_look(cx);
                    let ours = drawn(palette, cx);
                    let name = format!("{theme:?} {accent:06x?} on {wallpaper:06x?}");
                    // The message text is the theme's foreground for both
                    // sides, whatever wallpaper is chosen: not inked here.
                    failures.extend(
                        hidden(&name, &ours, look.text, &stops)
                            .into_iter()
                            .filter(|f| wallpaper.is_none() || !f.contains(": text #")),
                    );
                    let action = with_palette(palette, true, outgoing_action_color);
                    let call = with_palette(palette, true, || call_colors(true, false, true, cx).1);
                    assert_eq!(call, ours.accent, "{name}: call icon");
                    for &fill in &stops {
                        for (mark, color) in [
                            ("play disc", ours.disc),
                            ("replies bar", action),
                            ("call icon", call),
                        ] {
                            let ratio = contrast(on(color, fill), fill);
                            if ratio < MARK_MIN {
                                failures.push(format!("{name}: {mark} is {ratio:.2}"));
                            }
                        }
                    }
                    // Where the received color shows, yours look the same.
                    let primary = cx.theme().primary;
                    let received = rgb_alpha(primary).0;
                    let reads = stops.iter().all(|&fill| {
                        contrast(received, fill) >= MARK_MIN
                            && contrast(received, over(received, 0.18, fill)) >= MARK_MIN
                    });
                    if reads {
                        assert_eq!(rgb_alpha(ours.accent), rgb_alpha(primary), "{name}");
                        assert_eq!(rgb_alpha(ours.disc), rgb_alpha(primary), "{name}");
                    }
                }
            }
        }
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
