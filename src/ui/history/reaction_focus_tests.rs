//! What flies out of a chip when focus goes where no frame tick comes.

use super::reaction_copies_paint::COPIES_DRAWN;
use super::reaction_copies_tests::{add, open_custom, run};
use gpui_kit::{Empty, TestAppContext, VisualTestContext, px, size};
use quill::ids::ChatId;

/// A call window or What's New: Quill's, but no ticks come for it.
#[gpui_kit::test]
fn focus_on_a_window_the_clock_does_not_count_ends_the_copies(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_custom(cx);
    add(&app, &mut vcx);
    run(&app, &mut vcx, 400);
    assert!(COPIES_DRAWN.get() > 0, "in the air");
    let other = vcx.open_window(size(px(300.), px(200.)), |_, _| Empty);
    let mut other = VisualTestContext::from_window(other.into(), &vcx);
    other.update(|window, _| window.activate_window());
    run(&app, &mut vcx, 200);
    assert_eq!(COPIES_DRAWN.get(), 0, "stopped in mid-air");
}

#[gpui_kit::test]
fn leaving_quill_from_another_of_its_windows_ends_the_copies(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_custom(cx);
    let main = vcx.update(|window, _| window.window_handle());
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_chat_in_new_window(ChatId(12), window, cx)
        });
    });
    vcx.run_until_parked();
    let chat = vcx
        .windows()
        .into_iter()
        .find(|window| window.window_id() != main.window_id())
        .expect("the chat window");
    let mut chat = VisualTestContext::from_window(chat, &vcx);
    vcx.update(|window, _| window.activate_window());
    super::reaction_chip_tests::settle(&app, &mut vcx);
    add(&app, &mut vcx);
    run(&app, &mut vcx, 200);
    chat.update(|window, _| window.activate_window());
    run(&app, &mut vcx, 200);
    assert!(COPIES_DRAWN.get() > 0, "still flying");
    chat.deactivate_window();
    run(&app, &mut vcx, 200);
    assert_eq!(COPIES_DRAWN.get(), 0, "left standing");
}
