//! "Adaptive layout for wide screens", the UI half (`quill::chat_wide`):
//! the history's width and width class measured at paint, the wide column for
//! service rows and dates, and the Appearance checkbox.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::chrome::frame::RowColumn;
use super::history_anchor::HistoryMeasure;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::*;
use quill::bubble_layout::HistoryWidth;
use quill::chat_wide::{ChatLayout, WIDE_CHAT_WIDTH, is_chat_wide};
use quill::lang::{keys, tr};

/// The wide column inside a history row: centred content in it lands
/// where tdesktop centres it in `WideChatWidth()` from the history's edge.
/// `margin` is the row's own (`message.side_margin`): rows start that far
/// from the history's left edge, so the column is that much narrower on each
/// side inside a row.
pub(super) fn wide_column(wide: bool, margin: f32, content: impl IntoElement) -> AnyElement {
    if !wide {
        return content.into_any_element();
    }
    div()
        .w_full()
        .child(
            div()
                .w(px(WIDE_CHAT_WIDTH - 2. * margin))
                .max_w_full()
                .child(content),
        )
        .into_any_element()
}

/// The width bubble layout sees for a history `width` wide: floored to
/// whole [`WIDTH_STEP`]s, so dragging a window edge re-lays the rows out
/// every few pixels instead of every pixel, and the bubbles never
/// outgrow the pane.
pub(super) fn history_pane_width(width: f32) -> f32 {
    (width / WIDTH_STEP).floor() * WIDTH_STEP
}

/// Resize granularity of [`history_pane_width`], in logical pixels.
const WIDTH_STEP: f32 = 8.;

impl QuillApp {
    /// Until the history has painted, lays its bubbles out for `pane`, the
    /// width of the conversation pane it is about to fill, so the first
    /// frame is not the wide layout shrinking a frame later. The paint
    /// probe is the source of truth from then on.
    pub(in crate::ui) fn seed_history_width(&self, pane: f32) {
        if !self.history.measure.get().is_measured() {
            let rows = self.conversation_frame().row_column().width_in(pane);
            self.history
                .measure
                .set(HistoryMeasure::Seeded(HistoryWidth::new(
                    history_pane_width(rows),
                )));
        }
    }

    /// `Adaptive::isChatWide` for the history being built.
    pub(super) fn chat_wide(&self) -> bool {
        is_chat_wide(
            self.appearance.adaptive_for_wide,
            self.history.measure.get().layout(),
        )
    }

    /// Notes the history's width at paint (`HistoryWidget::recountChatWidth`)
    /// and renders again when it crosses `adaptiveChatWideWidth`, or when
    /// it changes how wide the bubbles may be (`HistoryWidth`, which reads
    /// the same for every wide history).
    pub(super) fn history_width_probe(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let measure = self.history.measure.clone();
        let app = cx.weak_entity();
        let screen = self.screen_epoch();
        // Floating lays the rows out in the centred column, whose sides
        // follow the pane.
        let column = self.conversation_frame().row_column();
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let width = column.width_in(f32::from(bounds.size.width));
                let now = ChatLayout::for_width(width);
                let measured = HistoryWidth::new(history_pane_width(width));
                let before = measure.replace(HistoryMeasure::Measured {
                    width: measured,
                    layout: now,
                    pane: bounds.size.width,
                });
                let layout_changed = before.layout() != now;
                let width_changed = before.width() != measured;
                // The column's sides moved: the rows' padding follows.
                let sides_moved = column != RowColumn::Pane && before.pane() != bounds.size.width;
                if sides_moved && !layout_changed && !width_changed {
                    let app = app.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = app.update(cx, |this, cx| {
                            this.in_screen_scope(screen, cx, |this, cx| {
                                this.in_window_of(window, cx, |this, _, cx| {
                                    this.notify_conversation(cx);
                                });
                            });
                        });
                    });
                }
                if layout_changed || width_changed {
                    let app = app.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = app.update(cx, |this, cx| {
                            this.in_screen_scope(screen, cx, |this, cx| {
                                // The history painted is this window's.
                                this.in_window_of(window, cx, |this, _, cx| {
                                    // Rows change height (photos join, dates
                                    // move). A new bubble width only changes
                                    // what the rows draw, not the rows: their
                                    // heights are measured again below.
                                    if layout_changed {
                                        this.history.invalidate_rows();
                                    }
                                    this.history
                                        .scroller
                                        .update(cx, |state, cx| state.remeasure(cx));
                                    cx.notify();
                                });
                            });
                        });
                    });
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full()
    }

    /// Settings → Appearance: tdesktop's "Adaptive layout for wide
    /// screens" checkbox, under "Tile background". Like tdesktop it shows
    /// only while the chat is wide enough for it to matter.
    pub(super) fn adaptive_wide_checkbox(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        (self.history.measure.get().layout() == ChatLayout::Wide).then(|| {
            Checkbox::new("appearance-adaptive-wide")
                .checked(self.appearance.adaptive_for_wide)
                .label(tr(keys::SETTINGS_ADAPTIVE_WIDE))
                .on_click(cx.listener(|this, &on, _, cx| {
                    // `set_appearance` measures every window's rows again.
                    this.set_appearance(cx, |a| a.adaptive_for_wide = on);
                    this.history.invalidate_rows();
                }))
                .into_any_element()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::history_pane_width;
    use quill::bubble_layout::HistoryWidth;

    #[test]
    fn the_pane_width_steps_down_and_never_exceeds_the_pane() {
        assert_eq!(history_pane_width(380.), 376.);
        assert_eq!(history_pane_width(383.9), 376.);
        assert_eq!(history_pane_width(384.), 384.);
        assert_eq!(history_pane_width(640.), 640.);
        let mut width = 0.;
        while width < 1300. {
            let stepped = history_pane_width(width);
            assert!(stepped <= width && width - stepped < 8., "{width}");
            width += 0.37;
        }
    }

    #[test]
    fn a_resize_drag_changes_the_width_once_per_step() {
        let seen = (380..640)
            .map(|px| HistoryWidth::new(history_pane_width(px as f32)))
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(seen.len(), 33);
        assert_eq!(
            HistoryWidth::new(history_pane_width(f32::NAN)),
            HistoryWidth::WIDE
        );
        assert_eq!(
            HistoryWidth::new(history_pane_width(f32::INFINITY)),
            HistoryWidth::WIDE
        );
    }
}
