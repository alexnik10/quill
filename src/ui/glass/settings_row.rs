//! Settings › Appearance › Glass effects: the switch, tagged Experimental,
//! and a caption that says why glass is paused when the system holds it
//! back.
#![deny(clippy::indexing_slicing)]

use crate::ui::QuillApp;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::theme::ActiveTheme;
use gpui_kit::component::{Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use quill::glass::{GlassLook, Material, SolidReason};
use quill::lang::{Key, keys, tr};

/// Windows Settings › Personalization › Colors, where "Transparency
/// effects" is (Microsoft, "Launch Windows Settings").
const WINDOWS_TRANSPARENCY: &str = "ms-settings:personalization-colors";

/// Whose system settings the captions name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum System {
    Windows,
    Mac,
    Other,
}

#[cfg(test)]
thread_local! {
    static TEST_SYSTEM: std::cell::Cell<Option<System>> = const { std::cell::Cell::new(None) };
}

impl System {
    fn current() -> Self {
        #[cfg(test)]
        if let Some(system) = TEST_SYSTEM.with(std::cell::Cell::get) {
            return system;
        }
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::Mac
        } else {
            Self::Other
        }
    }
}

/// The caption under the switch for a look. `theme_contrast`: Quill's own
/// high-contrast theme is on, so a contrast pause is not the system's alone.
pub(crate) fn caption(look: GlassLook, system: System, theme_contrast: bool) -> Key {
    match look {
        GlassLook::Solid(SolidReason::ReduceTransparency) => match system {
            System::Windows => keys::Q_PREFS_GLASS_PAUSED_TRANSPARENCY_WINDOWS,
            System::Mac => keys::Q_PREFS_GLASS_PAUSED_TRANSPARENCY_MACOS,
            System::Other => keys::Q_PREFS_GLASS_PAUSED_TRANSPARENCY,
        },
        GlassLook::Solid(SolidReason::HighContrast) if theme_contrast => {
            keys::Q_PREFS_GLASS_PAUSED_CONTRAST
        }
        GlassLook::Solid(SolidReason::HighContrast) => match system {
            System::Windows => keys::Q_PREFS_GLASS_PAUSED_CONTRAST_WINDOWS,
            System::Mac => keys::Q_PREFS_GLASS_PAUSED_CONTRAST_MACOS,
            System::Other => keys::Q_PREFS_GLASS_PAUSED_CONTRAST_SYSTEM,
        },
        GlassLook::Solid(SolidReason::SavingPower) => keys::Q_PREFS_GLASS_PAUSED_POWER,
        GlassLook::Solid(SolidReason::Unsupported) => keys::Q_PREFS_GLASS_UNAVAILABLE,
        GlassLook::Solid(SolidReason::Off) | GlassLook::Glass(_) => {
            keys::Q_PREFS_GLASS_EFFECTS_ABOUT
        }
    }
}

/// The system page that lifts the pause, when the row can open it. macOS
/// has no documented URL for its Accessibility display pane, so no link.
pub(crate) fn settings_page(look: GlassLook, system: System) -> Option<&'static str> {
    let transparency = look == GlassLook::Solid(SolidReason::ReduceTransparency);
    (transparency && system == System::Windows).then_some(WINDOWS_TRANSPARENCY)
}

impl QuillApp {
    pub(in crate::ui) fn appearance_glass_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let label = tr(keys::Q_PREFS_GLASS_EFFECTS);
        // The caption follows the switch: a pause only explains itself
        // when glass is chosen (the QUILL_GLASS override can draw glass
        // with the switch off).
        let look = match self.appearance.material {
            Material::Glass => super::look(cx),
            Material::Solid => GlassLook::Solid(SolidReason::Off),
        };
        let system = System::current();
        let control = Switch::new("appearance-glass-effects")
            .checked(self.appearance.material == Material::Glass)
            .accessibility_label(label)
            .on_click(cx.listener(|this, &on, _, cx| {
                let material = if on { Material::Glass } else { Material::Solid };
                this.set_appearance(cx, |appearance| appearance.material = material);
            }));
        let paused = matches!(look, GlassLook::Solid(reason) if reason != SolidReason::Off);
        let row = div()
            .flex()
            .items_center()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        h_flex().gap_2().child(div().text_sm().child(label)).child(
                            Tag::secondary()
                                .outline()
                                .small()
                                .child(tr(keys::Q_PREFS_GLASS_EXPERIMENTAL)),
                        ),
                    )
                    .child(
                        div()
                            .debug_selector(|| "appearance-glass-caption".into())
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .when(paused, |this| this.text_color(cx.theme().foreground))
                            .child(tr(caption(look, system, super::theme_contrast(cx)))),
                    )
                    .children(settings_page(look, system).map(|page| {
                        h_flex().child(
                            Button::new("appearance-glass-system-settings")
                                .label(tr(keys::GROUP_CALL_MAC_SETTINGS))
                                .link()
                                .xsmall()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let failure = tr(keys::Q_AV_COULDNT_OPEN_SYSTEM_SETTINGS);
                                    this.open_system_settings(page, failure, cx);
                                })),
                        )
                    })),
            )
            .child(div().flex_none().child(control));
        // Glassiness and the dials show while glass does: a paused look has
        // its caption.
        let glassiness = look.is_glass().then(|| self.glassiness_row(cx)).flatten();
        let tuner = look
            .is_glass()
            .then(|| self.glass_tuner_panel(cx))
            .flatten();
        let section = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(row)
            .children(glassiness)
            .children(tuner)
            .into_any_element();
        self.setting_spot(&["appearance.glass_effects"], section, cx)
    }
}

#[cfg(test)]
#[path = "settings_row_tests.rs"]
mod tests;
