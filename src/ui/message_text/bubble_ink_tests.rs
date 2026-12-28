use super::{Bubble, hex};
use crate::ui::chat_theme::{
    accent, accent_strong, bg_bubble_incoming, set_high_contrast, set_theme_mode, text_bright,
    text_on_fill,
};
use gpui_kit::component::ThemeMode;
use gpui_kit::{Hsla, Rgba, TestAppContext};
use quill::style::MetaColor;
use quill::theme_colorize::{WCAG_AA, contrast};

fn bubbles() -> [Bubble; 2] {
    [
        Bubble {
            fill: bg_bubble_incoming(),
            text: text_bright().into(),
        },
        Bubble {
            fill: accent_strong(),
            text: text_on_fill().into(),
        },
    ]
}

/// Whatever the choice, the time can be read: in light, dark and high
/// contrast, on their bubbles and on ours.
#[gpui_kit::test]
fn every_color_can_be_read_on_every_bubble(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    for (mode, high) in [
        (ThemeMode::Light, false),
        (ThemeMode::Dark, false),
        (ThemeMode::Dark, true),
    ] {
        cx.update(|cx| set_theme_mode(mode, None, cx));
        set_high_contrast(high);
        for bubble in bubbles() {
            assert_eq!(bubble.meta(MetaColor::Quiet), None);
            for color in [MetaColor::Text, MetaColor::Accent, MetaColor::Green] {
                let ink = Rgba::from(bubble.meta(color).expect("a color"));
                let read = contrast(hex(ink), hex(bubble.fill));
                let best = contrast(hex(bubble.text.into()), hex(bubble.fill));
                assert!(
                    read >= WCAG_AA.min(best),
                    "{mode:?} {high} {color:?}: {read}"
                );
                // On the text's side of the fill, never on the other.
                let light = |color: Rgba| Hsla::from(color).l > Hsla::from(bubble.fill).l;
                assert_eq!(light(ink), light(bubble.text.into()), "{mode:?} {color:?}");
            }
            let tint = Rgba::from(Hsla::from(bubble.fill).blend(bubble.tint()));
            let label = Rgba::from(bubble.readable_on_tint(accent()));
            let text = contrast(hex(bubble.text.into()), hex(tint));
            assert!(contrast(hex(label), hex(tint)) >= WCAG_AA.min(text));
            assert!(text >= 3.8, "{mode:?} {high}: {text}");
        }
    }
    set_high_contrast(false);
}
