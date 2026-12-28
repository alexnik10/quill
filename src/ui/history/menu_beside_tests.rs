//! A click on what is neither the message menu nor its reaction strip
//! closes the menu (issue 1762): the two differ in width and stand apart,
//! and the rest of the rectangle around them is outside. Real pointer
//! events over the reaction chips demo; nothing reaches Telegram.

use super::reaction_chip_tests::{bounds, frames, open, settle};
use super::reaction_strip_tests::open_chat_window;
use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::menu_states::MessageMenuState;
use gpui_kit::{
    Bounds, Entity, Modifiers, MouseButton, Pixels, Point, ScrollDelta, ScrollEvent, ScrollSource,
    TestAppContext, TouchPhase, VisualTestContext, point, px,
};
use quill::density::Density;
use quill::glass::Material;
use quill::ids::{ChatId, MessageId};
use quill::layout_style::LayoutStyle;
use quill::state::{MessageReactionOptions, MessageReactionsState, ReactionChoice};

const CHAT: ChatId = ChatId(11);
const MESSAGE: MessageId = MessageId(9_603);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Strip {
    /// The quick strip, wider than the menu's rows.
    Quick,
    /// One reaction: the strip is narrower than the menu.
    Short,
    /// Grown into every reaction.
    Grown,
}

fn show(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    window_chat: Option<ChatId>,
    strip: Strip,
    position: Point<Pixels>,
) {
    vcx.update(|window, cx| {
        // The entrance moves a glass menu on the wall clock.
        cx.set_reduce_motion(true);
        window.activate_window();
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.in_window_scope(window_chat, cx, |app, cx| {
                let session = app.demo_session.as_mut().expect("demo");
                crate::ui::demos::reaction_fixtures::seed_reaction_options(session, CHAT, MESSAGE);
                if strip == Strip::Short {
                    session.stickers.message_reaction_options.set(
                        CHAT,
                        MESSAGE,
                        MessageReactionsState::Ready(MessageReactionOptions {
                            chat_id: CHAT,
                            message_id: MESSAGE,
                            top: vec![ReactionChoice::Emoji("👍".into())],
                            recent: Vec::new(),
                            popular: Vec::new(),
                            allow_custom_emoji: false,
                            premium_locked: Vec::new(),
                            paid_offered: false,
                        }),
                    );
                }
                app.open_message_menu(
                    MessageMenuState {
                        chat_id: CHAT,
                        message_id: MESSAGE,
                        position,
                    },
                    window,
                    cx,
                );
                if strip == Strip::Grown {
                    app.message_ui.menu.expand_reactions();
                }
            });
        });
    });
    settle(app, vcx);
}

fn menu_position(app: &Entity<QuillApp>, vcx: &VisualTestContext) -> Option<Point<Pixels>> {
    app.read_with(vcx, |app, _| app.message_ui.menu.at().map(|at| at.position))
}

fn surfaces(vcx: &mut VisualTestContext) -> (Bounds<Pixels>, Bounds<Pixels>) {
    (
        bounds(vcx, "message-menu-reactions").expect("the strip"),
        bounds(vcx, "message-menu-panel").expect("the menu"),
    )
}

/// Inside the rectangle around both, on neither: beside the narrower one,
/// and in the gap between them.
fn outside(strip: Bounds<Pixels>, panel: Bounds<Pixels>) -> [(&'static str, Point<Pixels>); 3] {
    let (narrow, wide) = if strip.size.width < panel.size.width {
        (strip, panel)
    } else {
        (panel, strip)
    };
    assert!(
        wide.right() - narrow.right() > px(8.),
        "one is clearly wider: {strip:?} {panel:?}"
    );
    assert!(panel.top() > strip.bottom(), "a gap: {strip:?} {panel:?}");
    let gap = (strip.bottom() + panel.top()) / 2.;
    [
        (
            "just beside",
            point(narrow.right() + px(2.), narrow.center().y),
        ),
        (
            "far beside",
            point(wide.right() - px(2.), narrow.center().y),
        ),
        ("the gap", point(narrow.left() + px(20.), gap)),
    ]
}

/// On the strip and on the menu, their padding included.
fn on(strip: Bounds<Pixels>, panel: Bounds<Pixels>) -> [Point<Pixels>; 4] {
    [
        point(strip.left() + px(2.), strip.center().y),
        point(strip.right() - px(2.), strip.center().y),
        // Mid edges: a rounded corner's cut-off is not the menu.
        point(panel.center().x, panel.top() + px(2.)),
        point(panel.left() + px(2.), panel.center().y),
    ]
}

fn scroll(vcx: &mut VisualTestContext, position: Point<Pixels>) {
    vcx.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.), px(200.))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
    frames(vcx);
}

fn check(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    window_chat: Option<ChatId>,
    strip: Strip,
    position: Point<Pixels>,
    case: &str,
) {
    show(app, vcx, window_chat, strip, position);
    let (top, panel) = surfaces(vcx);
    match strip {
        Strip::Short => assert!(top.size.width < panel.size.width, "{case}"),
        Strip::Quick | Strip::Grown => assert!(top.size.width > panel.size.width, "{case}"),
    }
    // The history of the window the menu is in.
    let history = |vcx: &mut VisualTestContext| {
        app.update(vcx, |app, cx| {
            app.in_window_scope(window_chat, cx, |app, _| {
                app.history.painted_row_center(MESSAGE)
            })
        })
    };
    let was = history(vcx);
    for at in on(top, panel) {
        for button in [MouseButton::Left, MouseButton::Right] {
            vcx.simulate_mouse_down(at, button, Modifiers::default());
            vcx.simulate_mouse_up(at, button, Modifiers::default());
            frames(vcx);
            assert_eq!(
                menu_position(app, vcx),
                Some(position),
                "{case}: a {button:?} click at {at:?} is on the menu"
            );
        }
    }
    for (place, at) in outside(top, panel) {
        show(app, vcx, window_chat, strip, position);
        vcx.simulate_mouse_move(at, None, Modifiers::default());
        scroll(vcx, at);
        assert_eq!(history(vcx), was, "{case} {place}: nothing behind scrolls");
        assert_eq!(menu_position(app, vcx), Some(position), "{case} {place}");
        vcx.simulate_click(at, Modifiers::default());
        frames(vcx);
        assert_eq!(menu_position(app, vcx), None, "{case} {place}: left click");

        show(app, vcx, window_chat, strip, position);
        vcx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        vcx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        frames(vcx);
        // Closed, and the press went on: at most the menu of what is there.
        let now = menu_position(app, vcx);
        assert!(
            now.is_none() || now == Some(at),
            "{case} {place}: right press, {now:?}"
        );
        app.update(vcx, |app, cx| {
            app.message_ui.menu.close_message();
            cx.notify();
        });
        frames(vcx);
    }
}

fn every_strip(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    window_chat: Option<ChatId>,
    case: &str,
) {
    let viewport = vcx.update(|window, _| window.viewport_size());
    for strip in [Strip::Quick, Strip::Short, Strip::Grown] {
        for (place, position) in [
            ("in the middle", point(px(300.), px(200.))),
            // Near the right and bottom edges, where the menu is moved.
            (
                "in the corner",
                point(viewport.width - px(5.), viewport.height - px(5.)),
            ),
        ] {
            let case = format!("{case} {strip:?} {place}");
            check(app, vcx, window_chat, strip, position, &case);
        }
    }
}

fn dressed(
    cx: &mut TestAppContext,
    layout: LayoutStyle,
    density: Density,
    material: Material,
) -> (Entity<QuillApp>, VisualTestContext) {
    let (app, mut vcx) = open(cx);
    app.update(&mut vcx, |app, cx| {
        app.set_appearance(cx, |appearance| {
            appearance.layout = layout;
            appearance.density = density;
        });
        crate::ui::glass::set_choice(material, Default::default(), Default::default(), false, cx);
    });
    frames(&mut vcx);
    (app, vcx)
}

#[gpui_kit::test]
fn beside_the_menu_in_classic(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-menu-beside-classic");
    for (density, material) in [
        (Density::Standard, Material::Solid),
        (Density::Compact, Material::Glass),
    ] {
        let (app, mut vcx) = dressed(cx, LayoutStyle::Classic, density, material);
        let case = format!("Classic {density:?} {material:?}");
        every_strip(&app, &mut vcx, None, &case);
    }
}

#[gpui_kit::test]
fn beside_the_menu_in_floating(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-menu-beside-floating");
    for (density, material) in [
        (Density::Standard, Material::Glass),
        (Density::Compact, Material::Solid),
    ] {
        let (app, mut vcx) = dressed(cx, LayoutStyle::Floating, density, material);
        let case = format!("Floating {density:?} {material:?}");
        every_strip(&app, &mut vcx, None, &case);
    }
}

#[gpui_kit::test]
fn beside_the_menu_in_a_chat_window(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-menu-beside-window");
    let (app, mut main) = open(cx);
    let mut vcx = open_chat_window(&app, &mut main);
    every_strip(&app, &mut vcx, Some(CHAT), "chat window");
}
