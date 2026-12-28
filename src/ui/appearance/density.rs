//! Display density in the UI (Appearance → Compact mode): the sizes render
//! code reads (`QuillApp::shape`, from `quill::style`), the switch, and
//! the one step every appearance change that moves rows goes through.

use super::*;
use gpui_kit::component::Size;
use quill::density::Density;
use quill::style::{ControlSize, Shape, Situation, Style};
use std::sync::Arc;

/// The appearance settings that decide how tall rows are. When one changes,
/// the open lists are laid out again in place
/// ([`QuillApp::appearance_layout_changed`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct RowLayout {
    density: Density,
    preview_lines: u8,
    bubbles: bool,
    adaptive_for_wide: bool,
    layout: quill::layout_style::LayoutStyle,
    /// A style file's style, by its number.
    style: Option<u64>,
}

impl RowLayout {
    pub(super) fn of(prefs: &AppearancePrefs) -> Self {
        Self {
            density: prefs.density,
            preview_lines: prefs.preview_lines,
            bubbles: prefs.bubbles,
            adaptive_for_wide: prefs.adaptive_for_wide,
            layout: prefs.layout,
            style: prefs.style.as_ref().map(|style| style.number()),
        }
    }
}

impl QuillApp {
    /// The style in force.
    pub(in crate::ui) fn style(&self) -> &Arc<Style> {
        match &self.appearance.style {
            Some(style) => style,
            None => Style::built_in(self.layout_choice()),
        }
    }

    /// Every size the window whose state is in place draws with: the
    /// style's values for its look and the chosen density.
    pub(in crate::ui) fn shape(&self) -> Arc<Shape> {
        let at = Situation::of(self.look(), self.appearance.density);
        match &self.appearance.style {
            // Whole device pixels of this window: two monitors can differ,
            // and the interface scale counts.
            Some(style) => self.slices.window.scaled_shape(style, at),
            None => self.style().shape(at).clone(),
        }
    }

    /// The kit size of the density's controls (`Shape::controls`).
    pub(in crate::ui) fn control_size(&self) -> Size {
        match self.shape().controls {
            ControlSize::Medium => Size::Medium,
            ControlSize::Small => Size::Small,
        }
    }

    /// The kit draws its own parts for all windows alike: the title bar's
    /// height (dialogs, sheets and notifications keep clear of it), and the
    /// buttons, fields, dialogs and the rest (`part_shape`).
    pub(super) fn apply_kit_shape(&self, cx: &mut App) {
        let shape = self.style().at_full_width(self.appearance.density);
        let high_contrast = self.appearance.theme == ThemeChoice::HighContrast;
        super::part_shape::apply(&shape.control_sizes(), high_contrast, cx);
        let height = px(shape.title_bar_height);
        if cx
            .try_global::<Theme>()
            .is_some_and(|theme| theme.title_bar_height != height)
        {
            Theme::global_mut(cx).set_title_bar_height(height);
        }
    }

    /// A [`RowLayout`] setting changed: lay the open lists out again where
    /// they are. The chat list keeps its top row (it scrolls by pixels), each
    /// window's history measures its rows again around its anchor, and what
    /// was placed in the old sizes (a pinned-row drag, the tab strips'
    /// scroll to the selected tab) starts over.
    pub(in crate::ui) fn appearance_layout_changed(&mut self, cx: &mut Context<Self>) {
        self.chat_list.pin.end_drag();
        self.keep_chat_list_top();
        self.folders.tabs_revealed.set(None);
        self.folders.rail_revealed.set(None);
        self.search_ui.tabs_revealed.set(None);
        for window in self.every_window() {
            self.in_window_scope(window, cx, |app, cx| {
                app.chat_ui.tabs_revealed.set(None);
                app.history
                    .scroller
                    .update(cx, |state, cx| state.remeasure(cx));
                if let Some(view) = app.chat_ui.pinned_view.as_ref() {
                    let scroller = view.scroller.clone();
                    scroller.update(cx, |state, cx| state.remeasure(cx));
                }
            });
        }
        cx.refresh_windows();
    }

    pub(in crate::ui) fn appearance_compact_mode_section(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = tr(keys::Q_PREFS_COMPACT_MODE);
        let control = Switch::new("appearance-compact-mode")
            .checked(self.appearance.density == Density::Compact)
            .accessibility_label(label)
            .on_click(cx.listener(|this, &on, _, cx| {
                let density = if on {
                    Density::Compact
                } else {
                    Density::Standard
                };
                this.set_appearance(cx, |appearance| appearance.density = density);
            }));
        let row = self.appearance_toggle_section(
            cx,
            label,
            tr(keys::Q_PREFS_COMPACT_MODE_ABOUT),
            control.into_any_element(),
        );
        self.setting_spot(&["appearance.compact_mode"], row, cx)
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "density_tests.rs"]
mod tests;
