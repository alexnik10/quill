//! App themes on a demo `QuillApp`: the applied palette reaches the kit
//! and Quill's tokens, chats get the theme's bubbles, and the editor
//! previews live and reverts on cancel. Nothing here writes to disk.

use super::editor::{EditorRow, EditorSource};
use super::installed;
use crate::ui::app::QuillApp;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::component::theme::ActiveTheme;
use gpui_kit::{AppContext, Entity, Hsla, TestAppContext, VisualTestContext, px, rgb, size};
use quill::app_theme::{BuiltinTheme, PaletteKey, ThemeId};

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
    let app: Entity<QuillApp> = slot.borrow().clone().unwrap();
    let vcx = VisualTestContext::from_window(handle.into(), cx);
    (app, vcx)
}

fn applied_id(app: &QuillApp) -> Option<&ThemeId> {
    app.preferences.app_theme.applied.as_ref().map(|(id, _)| id)
}

/// Apply the prefs as they are now, in memory only.
fn reapply(app: &mut QuillApp, cx: &mut gpui_kit::Context<QuillApp>) {
    app.preferences.appearance_applied = None;
    app.apply_appearance(cx);
}

#[gpui_kit::test]
fn built_in_themes_drive_the_kit_tokens_and_chats(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, _, cx| {
        app.appearance.night_theme = ThemeId::Builtin(BuiltinTheme::Night);
        app.appearance.theme = quill::settings::ThemeChoice::Dark;
        app.appearance.auto_night = quill::settings::AutoNight::Off;
        reapply(app, cx);
        assert!(cx.theme().is_dark());
        assert_eq!(cx.theme().background, Hsla::from(rgb(0x282e33)));
        assert_eq!(installed(PaletteKey::WindowBgActive), Some(0x3fc1b0ff));
        assert_eq!(
            Hsla::from(crate::ui::chat_theme::accent_strong()),
            Hsla::from(rgb(0x3fc1b0))
        );
        // Chats without a theme get the theme's outgoing bubbles and
        // background.
        let defaults = app.default_chat_theme().expect("defaults");
        assert!(defaults.dark);
        assert_eq!(defaults.text_rgb, Some(0xf5f5f5));
        assert_eq!(
            defaults.settings.outgoing_fill,
            Some(quill::telegram::envelope::BackgroundFill::Solid(0x2a2f33))
        );
        assert_eq!(
            app.bubble_look(cx).outgoing_text(),
            Hsla::from(rgb(0xf5f5f5))
        );
        let look = app.chat_look(app.open_chat_id().map(|c| c.0), cx);
        let palette = app.history_palette(&look, cx);
        assert_eq!(
            crate::ui::chat_palette::with_palette(
                palette,
                true,
                crate::ui::chat_theme::text_on_fill
            ),
            rgb(0xf5f5f5)
        );
        assert!(app.theme_wallpaper().is_some());

        // An accent recolours the day theme; Classic shows light.
        app.appearance.theme = quill::settings::ThemeChoice::Light;
        app.appearance.day_theme = ThemeId::Builtin(BuiltinTheme::Classic);
        app.appearance
            .theme_accents
            .insert("classic".into(), 0xd46c99);
        reapply(app, cx);
        assert!(!cx.theme().is_dark());
        assert_eq!(app.applied_builtin_theme(), Some(BuiltinTheme::Classic));
        assert_ne!(installed(PaletteKey::WindowBgActive), Some(0x40a7e3ff));

        // High contrast keeps its own palette: nothing is installed.
        app.appearance.theme = quill::settings::ThemeChoice::HighContrast;
        reapply(app, cx);
        assert_eq!(installed(PaletteKey::WindowBg), None);
        assert!(app.default_chat_theme().is_none());
    });
}

/// Nobody who keeps the defaults sees a change: Quill Light and Quill Dark
/// install no palette, so the token pairs, the kit's colours with the old
/// accent override, the accent bubbles and the plain chat area stay.
#[gpui_kit::test]
fn quill_themes_are_the_defaults_and_look_as_before(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, _, cx| {
        for (choice, theme, accent_strong) in [
            (
                quill::settings::ThemeChoice::Light,
                BuiltinTheme::QuillLight,
                0x0969da,
            ),
            (
                quill::settings::ThemeChoice::Dark,
                BuiltinTheme::QuillDark,
                0x1f6feb,
            ),
        ] {
            app.appearance = quill::settings::AppearancePrefs {
                theme: choice,
                ..Default::default()
            };
            reapply(app, cx);
            assert_eq!(app.applied_builtin_theme(), Some(theme));
            assert_eq!(cx.theme().is_dark(), theme.is_dark());
            assert_eq!(installed(PaletteKey::WindowBg), None);
            assert!(app.default_chat_theme().is_none(), "accent bubbles stay");
            assert!(app.theme_wallpaper().is_none());
            let strong = crate::ui::chat_theme::accent_strong();
            assert_eq!(Hsla::from(strong), Hsla::from(rgb(accent_strong)));
            assert_eq!(cx.theme().primary, Hsla::from(strong));
            // The old single accent still re-points the kit's primary.
            app.appearance.accent_rgb = 0x8957e5;
            reapply(app, cx);
            assert_eq!(cx.theme().primary, Hsla::from(rgb(0x8957e5)));
            assert_eq!(installed(PaletteKey::WindowBg), None);
        }
    });
}

#[gpui_kit::test]
fn the_editor_previews_live_and_cancel_reverts(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, window, cx| {
        app.appearance.day_theme = ThemeId::Builtin(BuiltinTheme::Day);
        app.appearance.theme = quill::settings::ThemeChoice::Light;
        app.appearance.auto_night = quill::settings::AutoNight::Off;
        reapply(app, cx);
        app.open_theme_editor(EditorSource::Current, window, cx);
        assert!(app.preferences.app_theme.editor.is_some());
        app.select_editor_row(EditorRow::Key(PaletteKey::WindowBg), window, cx);
        app.editor_color_changed(Hsla::from(rgb(0x123456)), cx);
        assert_eq!(installed(PaletteKey::WindowBg), Some(0x123456ff));
        assert_eq!(cx.theme().background, Hsla::from(rgb(0x123456)));
        assert!(!cx.theme().is_dark(), "darkness follows the chat list");
        app.select_editor_row(EditorRow::Key(PaletteKey::DialogsBg), window, cx);
        app.editor_color_changed(Hsla::from(rgb(0x123456)), cx);
        assert!(cx.theme().is_dark(), "a dark chat list makes a dark theme");
        app.select_editor_row(EditorRow::Background, window, cx);
        app.editor_color_changed(Hsla::from(rgb(0x00ff00)), cx);
        assert_eq!(
            app.theme_wallpaper(),
            Some(crate::ui::wallpaper::Wallpaper::Solid(0x00ff00))
        );
        app.close_theme_editor(cx);
        assert_eq!(installed(PaletteKey::WindowBg), Some(0xffffffff));
        assert!(!cx.theme().is_dark());
    });
}

#[gpui_kit::test]
fn omarchy_theme_is_followed_until_another_is_chosen(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let root = quill::scratch::process_dir("quill-omarchy-ui");
    app.update(vcx, |app, cx| {
        app.demo_omarchy(&root);
        app.appearance.follow_omarchy = true;
        reapply(app, cx);
    });
    app.read_with(vcx, |app, _| {
        let (id, palette) = app.preferences.app_theme.applied.clone().expect("applied");
        assert_eq!(id, ThemeId::Omarchy);
        assert_eq!(palette.rgb(PaletteKey::WindowBg), 0x1a1b26);
        assert_eq!(installed(PaletteKey::WindowBgActive), Some(0x7aa2f7ff));
    });
    app.update(vcx, |app, cx| {
        app.choose_app_theme(ThemeId::Builtin(BuiltinTheme::Day), false, cx);
        reapply(app, cx);
    });
    app.read_with(vcx, |app, _| {
        assert!(!app.appearance.follow_omarchy);
        assert_eq!(
            app.preferences
                .app_theme
                .applied
                .as_ref()
                .map(|(id, _)| id.clone()),
            Some(ThemeId::Builtin(BuiltinTheme::Day))
        );
    });
    app.update(vcx, |app, cx| {
        app.follow_omarchy(cx);
        reapply(app, cx);
    });
    app.read_with(vcx, |app, _| {
        assert_eq!(
            app.preferences
                .app_theme
                .applied
                .as_ref()
                .map(|(id, _)| id.clone()),
            Some(ThemeId::Omarchy)
        );
    });
}

/// Switching to a custom theme reads its file (and decodes its picture)
/// off the UI thread: the theme on screen stays until the read is in,
/// then the appearance is applied again (here the file is missing, so
/// the built-in default for the mode shows).
#[gpui_kit::test]
fn a_custom_theme_is_read_off_the_ui_thread(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let missing = ThemeId::Custom("quill-test-no-such-theme-b9".into());
    app.update_in(vcx, |app, _, cx| {
        app.appearance.theme = quill::settings::ThemeChoice::Light;
        app.appearance.auto_night = quill::settings::AutoNight::Off;
        app.appearance.day_theme = ThemeId::Builtin(BuiltinTheme::Night);
        reapply(app, cx);
        assert!(cx.theme().is_dark(), "Night shows");
        app.appearance.day_theme = missing.clone();
        reapply(app, cx);
        assert!(cx.theme().is_dark(), "Night stays while the file is read");
        assert_eq!(
            applied_id(app),
            Some(&ThemeId::Builtin(BuiltinTheme::Night))
        );
    });
    vcx.run_until_parked();
    app.update_in(vcx, |app, _, cx| {
        assert!(!cx.theme().is_dark(), "the light default once it is read");
        assert_eq!(applied_id(app), Some(&ThemeId::default_day()));
    });
}

/// Edit on a custom theme reads it off the UI thread. Opening the current
/// theme's editor meanwhile wins: the late read neither replaces that
/// editor nor reports its own failure.
#[gpui_kit::test]
fn a_late_custom_read_leaves_a_newer_editor_alone(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let missing = "quill-test-no-such-theme-b9-editor".to_string();
    let note = app.read_with(vcx, |app, _| app.connection.status_note().to_string());
    app.update_in(vcx, |app, window, cx| {
        app.open_theme_editor(EditorSource::Custom(missing), window, cx);
        assert!(app.preferences.app_theme.editor.is_none(), "still reading");
        app.open_theme_editor(EditorSource::Current, window, cx);
    });
    vcx.run_until_parked();
    app.read_with(vcx, |app, _| {
        let editor = app.preferences.app_theme.editor.as_ref();
        assert!(editor.is_some_and(|editor| editor.editing.is_none()));
        assert_eq!(app.connection.status_note(), note);
    });
}

/// Closing Settings while a custom theme is read for the editor: the
/// editor does not pop up on its own afterwards.
#[gpui_kit::test]
fn closing_settings_drops_the_editor_read(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let missing = "quill-test-no-such-theme-b9-closed".to_string();
    let note = app.read_with(vcx, |app, _| app.connection.status_note().to_string());
    app.update_in(vcx, |app, window, cx| {
        app.open_theme_editor(EditorSource::Custom(missing), window, cx);
        app.close_settings();
    });
    vcx.run_until_parked();
    app.read_with(vcx, |app, _| {
        assert!(app.preferences.app_theme.editor.is_none());
        assert_eq!(app.connection.status_note(), note, "no load error either");
    });
}

/// A custom day theme and a custom night theme: once both are read,
/// switching between day and night shows the new mode's theme at once,
/// never the other mode's for a moment.
#[gpui_kit::test]
fn switching_between_two_custom_themes_never_shows_the_other(cx: &mut TestAppContext) {
    use quill::app_theme::{ThemeFile, store};
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let dir = QuillApp::themes_dir();
    let day = "quill-test-b9-custom-day".to_string();
    let night = "quill-test-b9-custom-night".to_string();
    for (name, theme) in [(&day, BuiltinTheme::Day), (&night, BuiltinTheme::Night)] {
        store::save(&dir, name, &ThemeFile::from_palette(&theme.palette())).expect("saved");
    }
    let show = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext, dark: bool| {
        app.update_in(vcx, |app, _, cx| {
            app.appearance.theme = if dark {
                quill::settings::ThemeChoice::Dark
            } else {
                quill::settings::ThemeChoice::Light
            };
            reapply(app, cx);
            applied_id(app).cloned()
        })
    };
    app.update_in(vcx, |app, _, _| {
        app.appearance.auto_night = quill::settings::AutoNight::Off;
        app.appearance.day_theme = ThemeId::Custom(day.clone());
        app.appearance.night_theme = ThemeId::Custom(night.clone());
    });
    // The first time each is read off the UI thread.
    show(&app, vcx, false);
    vcx.run_until_parked();
    show(&app, vcx, true);
    vcx.run_until_parked();
    for dark in [false, true, false] {
        let expected = ThemeId::Custom(if dark { night.clone() } else { day.clone() });
        assert_eq!(show(&app, vcx, dark), Some(expected));
    }
    for name in [&day, &night] {
        let _ = store::delete(&dir, name);
    }
}

/// A custom theme file that could not be read stands for one appearance
/// pass only: the pass after it reads the file again, instead of the
/// session keeping the built-in fallback.
#[test]
fn a_failed_theme_read_is_read_again_by_the_next_pass() {
    let mut themes = super::AppThemeUi::default();
    let palette = BuiltinTheme::QuillLight.palette_with_accent(None);
    themes.cache_palette("Mine".into(), None);
    assert!(
        themes.cached_palette("Mine").is_some_and(|p| p.is_none()),
        "the pass that read it sees the failure"
    );
    themes.forget_failed("Mine");
    assert!(
        themes.cached_palette("Mine").is_none(),
        "the next pass reads it"
    );
    // A read that worked stays cached.
    themes.cache_palette("Mine".into(), Some(palette));
    themes.forget_failed("Mine");
    assert!(themes.cached_palette("Mine").is_some_and(|p| p.is_some()));
}

/// Scheduled auto-night waits on one timer held by its stage; turning the
/// schedule off drops it, and nothing else wakes the app.
#[gpui_kit::test]
fn scheduled_auto_night_holds_one_timer_and_off_drops_it(cx: &mut TestAppContext) {
    use crate::ui::appearance::NightClock;
    use quill::settings::AutoNight;
    let (app, mut vcx) = new_app(cx);
    app.update(&mut vcx, |app, cx| {
        app.appearance.auto_night = AutoNight::Scheduled;
        app.appearance.night_start_minutes = 0;
        app.appearance.night_end_minutes = 720;
        app.apply_appearance(cx);
        assert!(matches!(
            app.preferences.night_clock,
            NightClock::Waiting { .. }
        ));
        app.appearance.auto_night = AutoNight::Off;
        app.apply_appearance(cx);
        assert!(matches!(app.preferences.night_clock, NightClock::Idle));
        // The empty window never changes: nothing to wait for.
        app.appearance.auto_night = AutoNight::Scheduled;
        app.appearance.night_start_minutes = 600;
        app.appearance.night_end_minutes = 600;
        app.apply_appearance(cx);
        assert!(matches!(app.preferences.night_clock, NightClock::Idle));
    });
}

/// Reloading an active custom theme file applies the new palette live to
/// the kit, installed tokens, chat defaults and theme wallpaper.
#[gpui_kit::test]
fn reloading_a_custom_theme_updates_palette_live(cx: &mut TestAppContext) {
    use quill::app_theme::{ThemeFile, store};
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let dir = QuillApp::themes_dir();
    let name = "quill-test-dynamic-reload".to_string();

    let mut first = ThemeFile::from_palette(&BuiltinTheme::Night.palette());
    first.set_color(PaletteKey::WindowBg, 0x1020_30ff);
    first.set_color(PaletteKey::DialogsBg, 0x1020_30ff);
    first.set_background(0x102030);
    store::save(&dir, &name, &first).expect("saved first");

    app.update_in(vcx, |app, _, cx| {
        app.appearance.auto_night = quill::settings::AutoNight::Off;
        app.appearance.theme = quill::settings::ThemeChoice::Dark;
        app.appearance.night_theme = ThemeId::Custom(name.clone());
        reapply(app, cx);
    });
    vcx.run_until_parked();

    app.read_with(vcx, |app, cx| {
        assert_eq!(applied_id(app), Some(&ThemeId::Custom(name.clone())));
        assert_eq!(installed(PaletteKey::WindowBg), Some(0x1020_30ff));
        assert_eq!(cx.theme().background, Hsla::from(rgb(0x102030)));
        assert_eq!(
            app.theme_wallpaper(),
            Some(crate::ui::wallpaper::Wallpaper::Solid(0x102030))
        );
    });

    let mut updated = ThemeFile::from_palette(&BuiltinTheme::Day.palette());
    updated.set_color(PaletteKey::WindowBg, 0xf0e0_d0ff);
    updated.set_color(PaletteKey::DialogsBg, 0xf0e0_d0ff);
    updated.set_background(0xf0e0d0);
    let reloaded = super::file_palette(&updated);

    app.update_in(vcx, |app, _, cx| {
        app.apply_reloaded_custom_theme(&name, reloaded, cx);
    });

    app.read_with(vcx, |app, cx| {
        assert_eq!(applied_id(app), Some(&ThemeId::Custom(name.clone())));
        assert_eq!(installed(PaletteKey::WindowBg), Some(0xf0e0_d0ff));
        assert_eq!(cx.theme().background, Hsla::from(rgb(0xf0e0d0)));
        assert!(!cx.theme().is_dark());
        assert_eq!(
            app.theme_wallpaper(),
            Some(crate::ui::wallpaper::Wallpaper::Solid(0xf0e0d0))
        );
    });

    let _ = store::delete(&dir, &name);
}

/// A live reload that lands while the theme's first read is still in flight
/// drops that read, so the older file contents never replace the reload.
#[gpui_kit::test]
fn live_reload_drops_an_in_flight_read_of_the_same_theme(cx: &mut TestAppContext) {
    use quill::app_theme::{ThemeFile, store};
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let dir = QuillApp::themes_dir();
    let name = "quill-test-reload-beats-read".to_string();

    let mut old = ThemeFile::from_palette(&BuiltinTheme::Night.palette());
    old.set_color(PaletteKey::WindowBg, 0x1020_30ff);
    store::save(&dir, &name, &old).expect("saved old");

    app.update_in(vcx, |app, _, cx| {
        app.appearance.auto_night = quill::settings::AutoNight::Off;
        app.appearance.theme = quill::settings::ThemeChoice::Dark;
        app.appearance.night_theme = ThemeId::Builtin(BuiltinTheme::Night);
        reapply(app, cx);
    });
    vcx.run_until_parked();

    let mut fresh = ThemeFile::from_palette(&BuiltinTheme::Night.palette());
    fresh.set_color(PaletteKey::WindowBg, 0x4050_60ff);
    let reloaded = super::file_palette(&fresh);
    app.update_in(vcx, |app, _, cx| {
        app.appearance.night_theme = ThemeId::Custom(name.clone());
        reapply(app, cx);
        assert!(
            app.preferences
                .app_theme
                .palette_read
                .as_ref()
                .is_some_and(|(reading, _)| reading == &name)
        );
        app.apply_reloaded_custom_theme(&name, reloaded, cx);
        assert!(app.preferences.app_theme.palette_read.is_none());
    });
    vcx.run_until_parked();

    app.read_with(vcx, |app, _| {
        assert_eq!(applied_id(app), Some(&ThemeId::Custom(name.clone())));
        assert_eq!(installed(PaletteKey::WindowBg), Some(0x4050_60ff));
    });
    let _ = store::delete(&dir, &name);
}

/// A watch whose directory went away goes back to `Idle`; a stale end for
/// another watch leaves the current one in place.
#[gpui_kit::test]
fn an_invalidated_theme_watch_goes_back_to_idle(cx: &mut TestAppContext) {
    use super::file_watch::{ThemeFileWatch, WatchEnd};
    use std::path::{Path, PathBuf};
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let path = PathBuf::from("/tmp/wal.tdesktop-theme");
    app.update_in(vcx, |app, _, cx| {
        app.preferences.app_theme.file_watch = ThemeFileWatch::Watching {
            name: "wal".into(),
            path: path.clone(),
            _task: gpui_kit::Task::ready(()),
        };
        app.end_custom_theme_watch(
            "wal",
            Path::new("/tmp/old.tdesktop-theme"),
            WatchEnd::Invalidated,
            cx,
        );
        assert!(matches!(
            app.preferences.app_theme.file_watch,
            ThemeFileWatch::Watching { .. }
        ));
        app.end_custom_theme_watch("wal", &path, WatchEnd::Invalidated, cx);
        assert!(matches!(
            app.preferences.app_theme.file_watch,
            ThemeFileWatch::Idle
        ));
    });
}
