//! Where the parts around the message field stand, in Classic and Floating:
//! the bot's Menu button beside the others, the emoji panel in its chat, the
//! attach menu over its button.

use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::appearance::test_window::{bounds, frames, open_demo};
use crate::ui::media_panel::PanelTab;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext, px, size};
use quill::density::Density;
use quill::layout_style::LayoutStyle;

const BOTH: [LayoutStyle; 2] = [LayoutStyle::Classic, LayoutStyle::Floating];

fn draw_in(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    layout: LayoutStyle,
    density: Density,
    width: f32,
) {
    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |appearance| {
            appearance.layout = layout;
            appearance.density = density;
        });
    });
    vcx.simulate_resize(size(px(width), px(700.)));
    frames(vcx);
}

#[gpui_kit::test]
fn the_bot_s_menu_is_level_with_the_buttons_beside_it(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-placement-menu");
    let (app, mut vcx) = open_demo(cx, "ready-bot-chat", 700.);
    let vcx = &mut vcx;
    for layout in BOTH {
        for density in [Density::Standard, Density::Compact] {
            draw_in(&app, vcx, layout, density, 1100.);
            let menu = bounds(vcx, "bot-menu");
            let attach = bounds(vcx, "composer-attach");
            assert_eq!(menu.center().y, attach.center().y, "{layout:?} {density:?}");
            assert!(menu.right() <= attach.left(), "{layout:?} {density:?}");
        }
    }
}

#[gpui_kit::test]
fn the_emoji_panel_is_whole_in_a_narrow_chat(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-placement-panel");
    let (app, mut vcx) = open_demo(cx, "ready-pin", 700.);
    let vcx = &mut vcx;
    for layout in BOTH {
        for width in [380., 420., 640., 1100.] {
            for tab in [PanelTab::Emoji, PanelTab::Stickers, PanelTab::Gifs] {
                draw_in(&app, vcx, layout, Density::Standard, width);
                app.update(vcx, |app, cx| app.open_media_panel(tab, cx));
                vcx.executor()
                    .advance_clock(std::time::Duration::from_secs(1));
                frames(vcx);
                let panel = bounds(vcx, "media-panel");
                let what = format!("{layout:?} {width}");
                assert!(panel.left() >= px(0.), "{what}");
                assert!(panel.right() <= px(width), "{what}: {panel:?}");
                if width >= 1100. {
                    assert_eq!(panel.size.width, px(404.), "{what}");
                }
                let close = bounds(vcx, "media-panel-close");
                assert!(close.right() <= panel.right(), "{what}");
                app.update(vcx, |app, cx| app.close_media_panel(cx));
                frames(vcx);
            }
        }
    }
}

#[gpui_kit::test]
fn the_attach_menu_leaves_its_button_free(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-placement-attach");
    let (app, mut vcx) = open_demo(cx, "ready-pin", 700.);
    let vcx = &mut vcx;
    for layout in BOTH {
        for width in [380., 1100.] {
            draw_in(&app, vcx, layout, Density::Standard, width);
            let button = bounds(vcx, "composer-attach");
            vcx.simulate_click(button.center(), Modifiers::default());
            frames(vcx);
            let menu = bounds(vcx, "popup-menu");
            assert!(
                menu.bottom() <= button.top(),
                "{layout:?} {width}: {menu:?}"
            );
            assert!(menu.top() >= px(0.) && menu.right() <= px(width));
            vcx.simulate_keystrokes("escape");
            frames(vcx);
            let gone = vcx.update(|window, _| window.try_find("popup-menu").is_none());
            assert!(gone, "{layout:?} {width}");
        }
    }
}
