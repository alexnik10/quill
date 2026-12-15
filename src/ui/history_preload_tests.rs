#![cfg(test)]
#![cfg(feature = "demo-capture")]
//! History pages are asked for three screens before the loaded window ends
//! (tdesktop `kPreloadHeightsCount`), measured on the kit scroller.

use super::history_fx::preload_due;
use gpui_kit::component::message_scroller::{
    MessageScrolled, MessageScroller, MessageScrollerState,
};
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ListAlignment, ListOffset, ParentElement as _,
    Render, Styled as _, TestAppContext, VisualTestContext, Window, div, px,
};

struct Harness {
    state: Entity<MessageScrollerState>,
}

impl Render for Harness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size(px(400.)).child(
            MessageScroller::new("messages", self.state.clone(), |_, _, _| {
                div().h(px(40.)).into_any_element()
            })
            .scrollbar(false)
            .jump_button(false),
        )
    }
}

#[gpui_kit::test]
fn distance_to_edges_counts_rows_not_laid_out_yet(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let state = cx.new(|cx| MessageScrollerState::new(30, cx));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Harness { state }
    });
    let draw = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });
    };
    let edges = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| state.read(cx).distance_to_edges())
            .map(|(above, below, viewport)| {
                (f32::from(above), f32::from(below), f32::from(viewport))
            })
    };
    draw(cx);

    // At the tail only the last rows were laid out; the ones above still
    // count, at the mean height (a row is 40px plus the 32px gap after it).
    let (above, below, viewport) = edges(cx).expect("laid out");
    assert!(below < 1., "at the tail: {below}");
    assert!(viewport > 300. && viewport <= 400., "viewport: {viewport}");
    assert!(
        (above - (30. * 72. - viewport)).abs() < 120.,
        "above the tail: {above}"
    );

    cx.update(|_, cx| state.update(cx, |state, cx| state.scroll_to_item(10, cx)));
    draw(cx);
    let (above, below, viewport) = edges(cx).expect("laid out");
    assert!((above - 720.).abs() < 40., "above row 10: {above}");
    assert!(
        (below - (30. * 72. - 720. - viewport)).abs() < 80.,
        "below: {below}"
    );
}

#[gpui_kit::test]
fn bottom_aligned_edges_visible_top_and_scroll_by(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let draw = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });
    };

    // Tall list aligned to bottom: `logical_scroll_top` reports item_count at
    // the end, while `visible_scroll_top`, `distance_to_edges`, and `scroll_by`
    // resolve from the real bottom-aligned position.
    let tall = cx.new(|cx| MessageScrollerState::new(30, cx).with_alignment(ListAlignment::Bottom));
    let (_, tall_cx) = cx.add_window_view({
        let state = tall.clone();
        move |_, _| Harness { state }
    });
    draw(tall_cx);

    tall_cx.update(|_, cx| {
        let state = tall.read(cx);
        assert_eq!(state.logical_scroll_top().item_ix, 30);
        assert!(state.is_following_tail());
        assert!(!state.is_scrolled_up());
        assert_eq!(state.top_anchor(), None);

        let visible = state.visible_scroll_top().expect("visible top");
        assert!(visible.item_ix < 30, "visible top: {visible:?}");

        let (above, below, viewport) = state.distance_to_edges().expect("laid out");
        assert!(below < px(1.), "at the tail: {below:?}");
        assert!(
            (f32::from(above) - (30. * 72. - f32::from(viewport))).abs() < 120.,
            "above the tail: {above:?} (viewport {viewport:?})"
        );
    });

    tall_cx.update(|_, cx| tall.update(cx, |state, cx| state.scroll_by(px(-100.), cx)));
    draw(tall_cx);

    tall_cx.update(|_, cx| {
        let state = tall.read(cx);
        assert!(state.logical_scroll_top().item_ix < 30);
        assert!(!state.is_following_tail());
        assert!(state.is_scrolled_up());
        let (_, below, _) = state.distance_to_edges().expect("laid out");
        assert!(
            (f32::from(below) - 100.).abs() < 20.,
            "scrolled up 100px from tail: {below:?}"
        );
    });

    // Short list aligned to bottom: `distance_to_edges` reports `above == 0`
    // and `below == 0`, while `visible_scroll_top` starts at row 0.
    let short = cx.new(|cx| MessageScrollerState::new(3, cx).with_alignment(ListAlignment::Bottom));
    let (_, short_cx) = cx.add_window_view({
        let state = short.clone();
        move |_, _| Harness { state }
    });
    draw(short_cx);

    short_cx.update(|_, cx| {
        let state = short.read(cx);
        assert_eq!(state.logical_scroll_top().item_ix, 3);
        assert_eq!(
            state.visible_scroll_top(),
            Some(ListOffset {
                item_ix: 0,
                offset_in_item: px(0.),
            })
        );
        assert!(state.is_following_tail());
        assert!(!state.is_scrolled_up());
        let (above, below, _) = state.distance_to_edges().expect("laid out");
        assert!(above < px(1.), "short list has nothing above: {above:?}");
        assert!(below < px(1.), "short list has nothing below: {below:?}");
    });
}

#[test]
fn a_page_is_due_three_screens_before_either_end() {
    let screen = px(500.);
    assert_eq!(preload_due(px(1500.), px(1501.), screen), (true, false));
    assert_eq!(preload_due(px(1501.), px(1500.), screen), (false, true));
    assert_eq!(preload_due(px(4000.), px(4000.), screen), (false, false));
    assert_eq!(preload_due(px(0.), px(0.), screen), (true, true));
}

/// Every scroll of the list emits `MessageScrolled`, while observers are
/// notified only when it starts or stops following the tail; the event says
/// which scrolls notified, so a view that does both handles each once.
#[gpui_kit::test]
fn each_scroll_emits_an_event_but_notifies_only_on_a_flip(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let state = cx.new(|cx| MessageScrollerState::new(60, cx));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Harness { state }
    });
    let events = std::rc::Rc::new(std::cell::Cell::new(0_u32));
    let notified_events = std::rc::Rc::new(std::cell::Cell::new(0_u32));
    let notifies = std::rc::Rc::new(std::cell::Cell::new(0_u32));
    let _subscriptions = cx.update(|_, cx| {
        let events = events.clone();
        let notified_events = notified_events.clone();
        let notifies = notifies.clone();
        (
            cx.subscribe(&state, move |_, event: &MessageScrolled, _| {
                events.set(events.get() + 1);
                if event.notified {
                    notified_events.set(notified_events.get() + 1);
                }
            }),
            cx.observe(&state, move |_, _| notifies.set(notifies.get() + 1)),
        )
    });
    let draw = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });
        cx.run_until_parked();
    };
    draw(cx);
    let wheel = |cx: &mut VisualTestContext, dy: f32| {
        cx.simulate_event(gpui_kit::ScrollEvent {
            position: gpui_kit::point(px(200.), px(200.)),
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(dy))),
            ..Default::default()
        });
        draw(cx);
    };
    wheel(cx, 300.);
    let (events_after_flip, notifies_after_flip) = (events.get(), notifies.get());
    assert!(events_after_flip >= 1, "the first scroll is reported");
    assert!(notifies_after_flip >= 1, "leaving the tail notifies");
    assert_eq!(
        notified_events.get(),
        1,
        "the scroll that left the tail says so"
    );
    for _ in 0..3 {
        wheel(cx, 40.);
    }
    assert!(
        events.get() >= events_after_flip + 3,
        "each scroll is reported: {}",
        events.get()
    );
    assert_eq!(
        notifies.get(),
        notifies_after_flip,
        "scrolls that stay scrolled up do not notify"
    );
    assert_eq!(notified_events.get(), 1, "and their events say so");
}
