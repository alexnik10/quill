//! A forum with more topics than fit scrolls to its last one (#1751), in the
//! topic column and in a one-column window, in both layouts and densities.
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use crate::ui::app::QuillApp;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, Bounds, Entity, Pixels, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px, size,
};
use quill::density::Density;
use quill::layout_style::LayoutStyle;

const FORUM: i64 = 16;

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..3 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

fn open(cx: &mut TestAppContext, width: f32) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-forum-topics");
    let handle = cx.open_window(size(px(width), px(700.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("the app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    frames(&mut vcx);
    (app, vcx)
}

/// `count` topics, ids 1000.., newest first, the last one the oldest.
fn fill(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, count: i32) {
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        session.deselect_topic();
        let seed = session.ordered_forum_topics(quill::ids::ChatId(FORUM))[0].clone();
        let topics = (0..count)
            .map(|ix| {
                let mut topic = seed.clone();
                topic.forum_topic_id = 1000 + ix;
                topic.name = format!("Topic number {ix}");
                topic.order = i64::from(count - ix);
                topic
            })
            .collect();
        session.threads.forum_topics.insert(FORUM, topics);
        cx.notify();
    });
    frames(vcx);
}

fn bounds(vcx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    vcx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"))
}

fn row(vcx: &mut VisualTestContext, id: i32) -> Bounds<Pixels> {
    vcx.update(|window, _| {
        let target = window.find(("forum-topic-row", id as u64));
        assert!(target.visible(), "row {id} is not visible");
        target.bounds()
    })
}

fn wheel(vcx: &mut VisualTestContext, over: Bounds<Pixels>, dy: f32) {
    vcx.simulate_event(ScrollEvent {
        position: over.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
        ..Default::default()
    });
    frames(vcx);
}

fn scrolls_to_the_last_topic(cx: &mut TestAppContext, width: f32, pane: &'static str) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("quill-forum-scroll");
    let (app, mut vcx) = open(cx, width);
    for layout in [LayoutStyle::Classic, LayoutStyle::Floating] {
        for density in [Density::Standard, Density::Compact] {
            app.update(&mut vcx, |app, cx| {
                app.set_appearance(cx, |appearance| {
                    appearance.layout = layout;
                    appearance.density = density;
                });
            });
            for count in [5, 40, 150] {
                fill(&app, &mut vcx, count);
                let height = app.update(&mut vcx, |app, _| app.shape().topic_row_height);
                let area = bounds(&mut vcx, pane);
                wheel(&mut vcx, area, -100_000.);
                let at = format!("{layout:?} {density:?} {count} topics at {width}");
                let last = row(&mut vcx, 1000 + count - 1);
                assert_eq!(last.size.height, px(height), "{at}: row height");
                assert!(last.bottom() <= area.bottom(), "{at}: last row cut off");
                assert!(last.top() >= area.top(), "{at}: last row above the list");
                wheel(&mut vcx, area, 100_000.);
                let first = row(&mut vcx, 1000);
                assert_eq!(first.size.height, px(height), "{at}: first row height");
            }
        }
    }
}

#[gpui_kit::test]
fn the_topic_column_scrolls_to_its_last_topic(cx: &mut TestAppContext) {
    scrolls_to_the_last_topic(cx, 1280., "forum-column");
}

#[gpui_kit::test]
fn a_one_column_window_scrolls_to_its_last_topic(cx: &mut TestAppContext) {
    scrolls_to_the_last_topic(cx, 460., "forum-column");
}

/// Many tabs: the strip (top, bottom) and the column (left) scroll to their
/// last tab with the mouse wheel.
#[gpui_kit::test]
fn the_topic_tabs_scroll_to_their_last_tab(cx: &mut TestAppContext) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("quill-forum-tabs-scroll");
    let (app, mut vcx) = open(cx, 1100.);
    app.update(&mut vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        session.threads.forum_tabs_supergroups.insert(FORUM);
        cx.notify();
    });
    fill(&app, &mut vcx, 60);
    // Top, Bottom, Left: the toggle's order.
    for vertical in [false, false, true] {
        let scroll = app.update(&mut vcx, |app, _| {
            let tabs = &app.history.subsection_tabs;
            if vertical {
                tabs.column.clone()
            } else {
                tabs.strip.clone()
            }
        });
        let area = scroll.bounds();
        wheel(&mut vcx, area, -100_000.);
        // "All" and 60 topics; the column's mark for more pages is not
        // there.
        // The item's bounds are its place in the content.
        let mut last = scroll.bounds_for_item(60).expect("the last tab");
        last.origin += scroll.offset();
        let area = scroll.bounds();
        assert!(
            last.right() <= area.right() + px(1.),
            "strip: {last:?} in {area:?}"
        );
        assert!(
            last.bottom() <= area.bottom() + px(1.),
            "column: {last:?} in {area:?}"
        );
        let moved = if vertical {
            scroll.offset().y
        } else {
            scroll.offset().x
        };
        assert!(moved < px(0.), "vertical {vertical}: nothing scrolled");
        app.update(&mut vcx, |app, cx| {
            let chat = app.open_chat_id().expect("open");
            let session = app.demo_session.as_mut().expect("demo session");
            session.cycle_subsection_tabs_mode(chat);
            cx.notify();
        });
        frames(&mut vcx);
    }
}

/// The manage dialog's list scrolls to its last topic.
#[gpui_kit::test]
fn the_manage_topics_box_scrolls_to_its_last_topic(cx: &mut TestAppContext) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("quill-forum-manage-scroll");
    let (app, mut vcx) = open(cx, 1280.);
    fill(&app, &mut vcx, 60);
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_forum_manage_dialog(quill::ids::ChatId(FORUM), window, cx);
        });
    });
    frames(&mut vcx);
    let area = bounds(&mut vcx, "forum-manage-list");
    wheel(&mut vcx, area, -100_000.);
    let last = bounds(&mut vcx, "forum-manage-row-1059");
    assert!(
        last.bottom() <= area.bottom() + px(1.),
        "{last:?} in {area:?}"
    );
}

/// Peeking at the chat list on a narrow window draws the topics in the
/// conversation's place: that list scrolls too.
#[gpui_kit::test]
fn the_topics_in_the_conversation_pane_scroll(cx: &mut TestAppContext) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("quill-forum-pane-scroll");
    let (app, mut vcx) = open(cx, 900.);
    fill(&app, &mut vcx, 60);
    app.update(&mut vcx, |app, cx| {
        app.history.forum_peek = crate::ui::history_state::ForumPeek::Chats {
            forum: quill::ids::ChatId(FORUM),
        };
        cx.notify();
    });
    frames(&mut vcx);
    assert!(vcx.debug_bounds("forum-column").is_none(), "no column here");
    let area = app.update(&mut vcx, |app, _| app.history.topic_list.handle.bounds());
    wheel(&mut vcx, area, -100_000.);
    let last = row(&mut vcx, 1059);
    assert!(last.bottom() <= area.bottom() && last.top() >= area.top());
}
