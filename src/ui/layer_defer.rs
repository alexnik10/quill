//! Deferred overlays whose paint priority resolves inside the active dialog
//! layer (`gpui_base::layer_priority`).
//!
//! `Dialog` builders run during `Root::render_dialogs` before `LayerScope`
//! installs the dialog's priority base during `request_layout`. Wrapping
//! `deferred(...)` in a `RenderOnce` delays `gpui_base::layer_priority` until
//! `request_layout`, so popups, dismiss covers, and drop targets hosted inside
//! a dialog paint above their own dialog (`layer_base + 10`) and below any
//! dialog stacked on top (`next_layer_base + 10`).
#![deny(clippy::indexing_slicing)]

use gpui_kit::*;

#[derive(IntoElement)]
struct LayeredDeferred {
    child: AnyElement,
    window_priority: usize,
    dialog_priority: usize,
}

impl RenderOnce for LayeredDeferred {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let priority = if gpui_base::layer_priority(0) == 0 {
            self.window_priority
        } else {
            gpui_base::layer_priority(self.dialog_priority)
        };
        deferred(self.child).with_priority(priority)
    }
}

/// Defers `child` at `gpui_base::layer_priority(priority)`, evaluated during
/// layout when the enclosing dialog's `LayerScope` is active.
pub(in crate::ui) fn deferred_in_layer(child: impl IntoElement, priority: usize) -> AnyElement {
    LayeredDeferred {
        child: child.into_any_element(),
        window_priority: priority,
        dialog_priority: priority,
    }
    .into_any_element()
}

/// Defers `child` at `window_priority` outside any dialog, or at
/// `gpui_base::layer_priority(dialog_priority)` when hosted inside a dialog.
pub(in crate::ui) fn deferred_in_layer_or(
    child: impl IntoElement,
    window_priority: usize,
    dialog_priority: usize,
) -> AnyElement {
    LayeredDeferred {
        child: child.into_any_element(),
        window_priority,
        dialog_priority,
    }
    .into_any_element()
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "demo-capture")]
    use gpui_kit::component::{Root, WindowExt as _};
    #[cfg(feature = "demo-capture")]
    use gpui_kit::{
        App, AppContext, Context, IntoElement, ParentElement, Render, RenderOnce, Styled,
        TestAppContext, VisualTestContext, Window, div, px, size,
    };
    #[cfg(feature = "demo-capture")]
    use std::cell::Cell;
    #[cfg(feature = "demo-capture")]
    use std::rc::Rc;

    #[cfg(feature = "demo-capture")]
    #[derive(IntoElement)]
    struct PriorityProbe {
        priority: usize,
        recorded: Rc<Cell<Option<usize>>>,
    }

    #[cfg(feature = "demo-capture")]
    impl RenderOnce for PriorityProbe {
        fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
            self.recorded
                .set(Some(gpui_base::layer_priority(self.priority)));
            div()
        }
    }

    #[cfg(feature = "demo-capture")]
    struct ProbeHost {
        window_prio: Rc<Cell<Option<usize>>>,
    }

    #[cfg(feature = "demo-capture")]
    impl Render for ProbeHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(PriorityProbe {
                priority: gpui_base::POPUP_PRIORITY,
                recorded: self.window_prio.clone(),
            })
        }
    }

    #[cfg(feature = "demo-capture")]
    #[gpui_kit::test]
    fn dialog_hosted_layers_resolve_above_their_dialog_and_below_stacked_dialogs(
        cx: &mut TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let window_prio = Rc::new(Cell::new(None));
        let window_prio_in = window_prio.clone();
        let handle = cx.open_window(size(px(800.), px(600.)), move |window, cx| {
            let host = cx.new(|_| ProbeHost {
                window_prio: window_prio_in,
            });
            Root::new(host, window, cx)
        });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        let dialog_0_prio = Rc::new(Cell::new(None));
        let dialog_1_prio = Rc::new(Cell::new(None));
        let p0 = dialog_0_prio.clone();
        let p1 = dialog_1_prio.clone();

        vcx.update(|window, cx| {
            window.open_dialog(cx, move |dialog, _, _| {
                let p0 = p0.clone();
                dialog.title("First").child(PriorityProbe {
                    priority: gpui_base::POPUP_PRIORITY,
                    recorded: p0,
                })
            });
            window.open_dialog(cx, move |dialog, _, _| {
                let p1 = p1.clone();
                dialog.title("Second").child(PriorityProbe {
                    priority: gpui_base::POPUP_PRIORITY,
                    recorded: p1,
                })
            });
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| window.draw(cx).clear(cx));

        let win = window_prio.get();
        let d0 = dialog_0_prio.get();
        let d1 = dialog_1_prio.get();
        assert_eq!(win, Some(gpui_base::POPUP_PRIORITY));
        assert_eq!(d0, Some(1000 + gpui_base::POPUP_PRIORITY));
        assert_eq!(d1, Some(2000 + gpui_base::POPUP_PRIORITY));
        assert!(
            2000 + gpui_base::POPUP_PRIORITY < gpui_base::TOP_PRIORITY,
            "dialog popups must stay below TOP_PRIORITY"
        );
    }

    #[test]
    fn takeover_priority_sits_above_kit_top_priority() {
        assert!(
            crate::ui::agent_takeover::TAKEOVER_PRIORITY > gpui_base::TOP_PRIORITY,
            "agent takeover must stay above TOP_PRIORITY notifications and tooltips"
        );
    }
}
