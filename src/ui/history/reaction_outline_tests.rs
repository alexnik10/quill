//! UI tests of the outline of your own chip, on the same demo.

use super::reaction_chip_tests::{bounds, only, open, settle};
use crate::ui::app::QuillApp;
use gpui_kit::component::ThemeMode;
use gpui_kit::{App, Entity, TestAppContext, Window};

const CUSTOM: i64 = 9_602;

fn ringed_in(mode: ThemeMode, cx: &mut TestAppContext) -> bool {
    ringed_with(
        move |app, window, cx| {
            let _ = app;
            crate::ui::chat_theme::set_theme_mode(mode, Some(window), cx);
        },
        cx,
    )
}

/// Whether your chip on your own bubble is outlined once `looks` has run.
fn ringed_with(
    looks: impl FnOnce(&Entity<QuillApp>, &mut Window, &mut App),
    cx: &mut TestAppContext,
) -> bool {
    let (app, mut vcx) = open(cx);
    only(&app, &mut vcx, &[CUSTOM]);
    vcx.update(|window, cx| looks(&app, window, cx));
    app.update(&mut vcx, |_, cx| cx.notify());
    settle(&app, &mut vcx);
    assert!(bounds(&mut vcx, "reaction-chip-9602-0").is_some());
    bounds(&mut vcx, "reaction-chip-ring-9602-0").is_some()
}

fn appearance(
    change: impl FnOnce(&mut quill::settings::AppearancePrefs) + 'static,
) -> impl FnOnce(&Entity<QuillApp>, &mut Window, &mut App) {
    // In memory only: `set_appearance` saves to a file the tests share.
    move |app, _, cx| {
        app.update(cx, |app, cx| {
            change(&mut app.appearance);
            app.apply_appearance(cx);
        })
    }
}

#[gpui_kit::test]
fn your_chip_on_your_own_bubble_is_outlined_on_light(cx: &mut TestAppContext) {
    assert!(ringed_in(ThemeMode::Light, cx));
}

#[gpui_kit::test]
fn on_dark_it_already_has_an_edge(cx: &mut TestAppContext) {
    assert!(!ringed_in(ThemeMode::Dark, cx));
}

/// Classic colors your bubble, so the chip already stands out of it.
#[gpui_kit::test]
fn no_outline_on_a_bubble_of_another_color(cx: &mut TestAppContext) {
    let classic = quill::app_theme::ThemeId::Builtin(quill::app_theme::BuiltinTheme::Classic);
    assert!(!ringed_with(
        appearance(move |prefs| prefs.day_theme = classic),
        cx
    ));
}

#[gpui_kit::test]
fn no_outline_without_bubbles(cx: &mut TestAppContext) {
    assert!(!ringed_with(appearance(|prefs| prefs.bubbles = false), cx));
}
