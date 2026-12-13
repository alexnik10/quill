//! Step sliders of the Data & Storage settings and the auto-delete picker.
//!
//! tdesktop picks one of a fixed list of values with a slider
//! (`Ui::MediaSlider::setPseudoDiscrete`): the auto-download size caps
//! (`boxes/auto_download_box.cpp`, `AddSizeLimitSlider`) and the local storage
//! limits (`settings/sections/settings_local_storage.cpp`,
//! `createLimitsSlider`). Here each is a kit `Slider` over the step index,
//! `0..steps`, with a step of 1. The slider only chooses the position; the
//! value shown next to it comes from the step list (`quill::limit_steps`).
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::*;
use gpui_kit::*;
use quill::limit_steps::{CAP_STEPS, KEEP_STEPS, SIZE_STEPS};
use quill::limit_steps::{keep_limit_at, size_limit_at};
use std::collections::HashMap;

/// Which step slider an event or a row belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum StepSlider {
    /// A size limit of the automatic media download box.
    AutoDownloadLimit(quill::settings::AutoDownloadLimitGroup),
    /// Local storage "Total size limit".
    StorageSize,
    /// Local storage "Clear files older than".
    StorageKeep,
    /// The auto-delete timer of the chat the picker is open for.
    AutoDelete,
}

impl StepSlider {
    /// How many positions the slider has.
    pub(super) fn steps(self) -> usize {
        match self {
            Self::AutoDownloadLimit(_) => CAP_STEPS,
            Self::StorageSize => SIZE_STEPS,
            Self::StorageKeep => KEEP_STEPS,
            // Step 0 is Off, then the fixed periods.
            Self::AutoDelete => quill::auto_delete::TTL_CHOICES.len() + 1,
        }
    }
}

/// The two storage limit sliders between a drag step and the answer to the
/// limits their release sent: if the release never arrives (the pointer
/// was lost), the page's leave sends what the sliders were left on; if the
/// send fails or TDLib refuses, the sliders go back to the limits TDLib
/// holds (`settle_storage_sliders`).
#[derive(Default)]
pub(crate) enum StorageDrag {
    #[default]
    Settled,
    Moved {
        account: quill::ids::AccountKey,
        size: Option<i64>,
        keep: Option<i64>,
    },
    /// The release sent its limits: the requests it waits for. The stage
    /// ends when all are answered (`settle_storage_sliders`), on the limits
    /// TDLib holds if one failed.
    Sent {
        account: quill::ids::AccountKey,
        requests: Vec<quill::ids::RequestId>,
    },
}

/// The live slider entities, by role.
#[derive(Default)]
pub(crate) struct IndexSliders {
    map: HashMap<StepSlider, Entity<SliderState>>,
    pub(super) storage: StorageDrag,
}

impl crate::ui::on_screen::Farewell for IndexSliders {}

impl IndexSliders {
    pub(super) fn get(&self, key: StepSlider) -> Option<&Entity<SliderState>> {
        self.map.get(&key)
    }

    pub(super) fn contains(&self, key: StepSlider) -> bool {
        self.map.contains_key(&key)
    }

    pub(super) fn remove(&mut self, key: StepSlider) {
        self.map.remove(&key);
    }

    /// The position the slider is on, `None` while it does not exist.
    pub(super) fn index(&self, key: StepSlider, cx: &App) -> Option<usize> {
        self.get(key)
            .map(|slider| position(slider.read(cx).value().end(), key.steps()))
    }
}

/// A slider value as a step index.
fn position(value: f32, steps: usize) -> usize {
    let top = steps.saturating_sub(1);
    // The clamp keeps the cast in range; NaN rounds to 0.
    value.round().clamp(0.0, top as f32) as usize
}

impl QuillApp {
    /// Create (or recreate) the slider for `key` on step `start`.
    pub(super) fn set_step_slider(
        &mut self,
        key: StepSlider,
        start: usize,
        cx: &mut Context<Self>,
    ) {
        let top = key.steps().saturating_sub(1);
        let slider = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(top as f32)
                .step(1.0)
                .default_value(start.min(top) as f32)
        });
        cx.subscribe(&slider, move |this, _, event: &SliderEvent, cx| {
            this.on_step_slider(key, event, cx);
        })
        .detach();
        self.index_sliders.map.insert(key, slider);
    }

    /// A slider moved (`Change`, while dragging) or was let go (`Release`).
    fn on_step_slider(&mut self, key: StepSlider, event: &SliderEvent, cx: &mut Context<Self>) {
        let (SliderEvent::Change(_) | SliderEvent::Release(_)) = event;
        match key {
            // The box reads its sliders when it is saved.
            StepSlider::AutoDownloadLimit(_) => {}
            StepSlider::StorageSize | StepSlider::StorageKeep => {
                // tdesktop applies on every move; one `setOption` round per
                // drag step would flood TDLib, so the release applies, or
                // the page's leave if no release came.
                if matches!(event, SliderEvent::Release(_)) {
                    self.index_sliders.storage = StorageDrag::Settled;
                    self.apply_storage_sliders(cx);
                } else if let Some(account) = self.session().map(|s| s.account.clone()) {
                    let (size, keep) = self.storage_slider_limits(cx);
                    self.index_sliders.storage = StorageDrag::Moved {
                        account,
                        size,
                        keep,
                    };
                }
            }
            StepSlider::AutoDelete => {}
        }
        cx.notify();
    }

    /// The limits the two storage sliders are on.
    pub(super) fn storage_slider_limits(&self, cx: &App) -> (Option<i64>, Option<i64>) {
        let sliders = &self.index_sliders;
        let size = sliders
            .index(StepSlider::StorageSize, cx)
            .and_then(size_limit_at);
        let keep = sliders
            .index(StepSlider::StorageKeep, cx)
            .and_then(keep_limit_at);
        (size, keep)
    }

    /// The label above a slider: the title on the left, the value on the
    /// right (tdesktop `createLimitsSlider`), then the slider.
    pub(super) fn step_slider_row(
        &self,
        key: StepSlider,
        id: &'static str,
        title: String,
        value: String,
        cx: &App,
    ) -> Option<AnyElement> {
        let slider = self.index_sliders.get(key)?;
        Some(
            div()
                .id(id)
                .test_support()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(div().text_sm().child(title.clone()))
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .text_color(cx.theme().primary)
                                .child(value.clone()),
                        ),
                )
                .child(
                    Slider::new(slider)
                        .accessibility_label(title)
                        .accessibility_value(value),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "index_sliders_tests.rs"]
mod live_tests;

#[cfg(test)]
mod tests {
    use super::position;

    #[test]
    fn positions_round_and_clamp() {
        assert_eq!(position(0.0, 100), 0);
        assert_eq!(position(3.4, 100), 3);
        assert_eq!(position(3.6, 100), 4);
        assert_eq!(position(250.0, 100), 99);
        assert_eq!(position(-4.0, 100), 0);
        assert_eq!(position(f32::NAN, 100), 0);
    }
}
