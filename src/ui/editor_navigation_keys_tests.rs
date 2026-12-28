#![cfg(test)]
#![cfg(feature = "demo-capture")]
//! GPUI key-dispatch tests for Home, End, PageUp, PageDown (and Shift+
//! variants) across focused composer/text inputs vs unfocused chat history
//! (issue #1642).

use crate::ui::app::QuillApp;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AccessibleAction, AppContext, Entity, Focusable, TestAppContext, VisualTestContext, px, size,
};
use quill::composer::ComposerEdit;
use quill::diagnostics::{DiagnosticSink, MemorySink};
use quill::ids::{ChatId, MessageId};
use quill::lang::{keys, tr};
use quill::telegram::client::copy_and_parse;
use quill::telegram::envelope::MessageContent;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

const CHAT_A: ChatId = ChatId(11);
const CHAT_B: ChatId = ChatId(12);

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..4 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
    vcx.run_until_parked();
}

fn open_scrollable_chat(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    // Production order: gpui-kit base bindings first, then Quill bindings.
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-chats");
    let handle = cx.open_window(size(px(1100.), px(700.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        let focus = view.focus_handle(cx);
        window.focus(&focus, cx);
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.update(|window, _| window.activate_window());
    app.update(&mut vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
            let seq = AtomicU64::new(session.last_seq);
            for id in 1_000..1_080 {
                let json = format!(
                    r#"{{"@type":"updateNewMessage","message":{{"id":{id},"chat_id":11,"is_outgoing":false,"date":{},"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"Message {id} with enough words to fill a chat row cleanly","entities":[]}}}}}}}}"#,
                    1_790_000_000 + id * 60
                );
                if let Some(owned) = copy_and_parse(&json, &seq, &sink) {
                    session.apply(owned);
                }
            }
            let newest = 1_079;
            let last_json = format!(
                r#"{{"@type":"updateChatLastMessage","chat_id":11,"last_message":{{"id":{newest},"chat_id":11,"is_outgoing":false,"date":{},"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"Message {newest}","entities":[]}}}}}},"positions":[]}}"#,
                1_790_000_000 + newest * 60
            );
            if let Some(owned) = copy_and_parse(&last_json, &seq, &sink) {
                session.apply(owned);
            }
            let read_json = r#"{"@type":"updateChatReadInbox","chat_id":11,"last_read_inbox_message_id":1079,"unread_count":0}"#;
            if let Some(owned) = copy_and_parse(read_json, &seq, &sink) {
                session.apply(owned);
            }
        }
        cx.notify();
    });
    frames(&mut vcx);
    for chat in [CHAT_B, CHAT_A] {
        app.update_in(&mut vcx, |app, window, cx| {
            app.select_listed_chat(chat, window, cx);
        });
        frames(&mut vcx);
    }
    (app, vcx)
}

fn scroll_history_middle(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> (usize, usize) {
    app.update(vcx, |app, cx| {
        app.history
            .scroller
            .update(cx, |state, cx| state.scroll_to_item(40, cx));
        cx.notify();
    });
    frames(vcx);
    let probe = app
        .read_with(vcx, |app, _| app.history.scroll_view_probe.get())
        .expect("visible history rows");
    let count = app.read_with(vcx, |app, cx| app.history.scroller.read(cx).item_count());
    assert!(
        probe.0 > 5 && probe.1 + 5 < count,
        "probe={probe:?} count={count}"
    );
    probe
}

fn history_probe(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> (usize, usize) {
    app.read_with(vcx, |app, _| app.history.scroll_view_probe.get())
        .expect("visible history rows")
}

fn set_composer(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    text: &str,
    cursor: usize,
    focus: bool,
) {
    app.update_in(vcx, |app, window, cx| {
        app.composer.update(cx, |input, cx| {
            input.set_value(text, window, cx);
            input.set_selections(vec![(cursor..cursor, false)], cx);
            if focus {
                input.focus(window, cx);
            }
        });
        cx.notify();
    });
    frames(vcx);
}

#[gpui_kit::test]
fn focused_composer_single_line_keeps_home_end_and_page_keys(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_scrollable_chat(cx);
    let vcx = &mut vcx;
    let initial_probe = scroll_history_middle(&app, vcx);

    let text = "alpha beta gamma";
    let len = text.len();
    set_composer(&app, vcx, text, 6, true);

    vcx.simulate_keystrokes("home");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).cursor()),
        0
    );
    assert_eq!(history_probe(&app, vcx), initial_probe);

    vcx.simulate_keystrokes("end");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).cursor()),
        len
    );
    assert_eq!(history_probe(&app, vcx), initial_probe);

    set_composer(&app, vcx, text, 6, true);
    vcx.simulate_keystrokes("shift-home");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).selected_range()),
        0..6
    );
    assert_eq!(history_probe(&app, vcx), initial_probe);

    set_composer(&app, vcx, text, 6, true);
    vcx.simulate_keystrokes("shift-end");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).selected_range()),
        6..len
    );
    assert_eq!(history_probe(&app, vcx), initial_probe);

    // On a single-line draft, PageUp/PageDown move to 0/end first rather than scrolling history.
    set_composer(&app, vcx, text, 6, true);
    vcx.simulate_keystrokes("pageup");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).cursor()),
        0
    );
    assert_eq!(history_probe(&app, vcx), initial_probe);

    vcx.simulate_keystrokes("pagedown");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).cursor()),
        len
    );
    assert_eq!(history_probe(&app, vcx), initial_probe);

    set_composer(&app, vcx, text, 6, true);
    vcx.simulate_keystrokes("shift-pageup");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).selected_range()),
        0..6
    );
    assert_eq!(history_probe(&app, vcx), initial_probe);

    set_composer(&app, vcx, text, 6, true);
    vcx.simulate_keystrokes("shift-pagedown");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).selected_range()),
        6..len
    );
    assert_eq!(history_probe(&app, vcx), initial_probe);
}

#[gpui_kit::test]
fn focused_composer_multiline_draft_navigates_and_selects_in_editor(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_scrollable_chat(cx);
    let vcx = &mut vcx;
    let pre_probe = scroll_history_middle(&app, vcx);

    let lines: Vec<String> = (1..=20).map(|i| format!("line {i:02}")).collect();
    let draft = lines.join("\n");
    let line10_start: usize = lines[..9].iter().map(|l| l.len() + 1).sum();
    let line10_end = line10_start + lines[9].len();
    let mid_cursor = line10_start + 3;

    set_composer(&app, vcx, &draft, mid_cursor, true);
    let initial_probe = history_probe(&app, vcx);
    assert_eq!(initial_probe.0, pre_probe.0);

    vcx.simulate_keystrokes("home");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).cursor()),
        line10_start
    );
    assert_eq!(history_probe(&app, vcx), initial_probe);

    vcx.simulate_keystrokes("end");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).cursor()),
        line10_end
    );
    assert_eq!(history_probe(&app, vcx), initial_probe);

    set_composer(&app, vcx, &draft, mid_cursor, true);
    vcx.simulate_keystrokes("shift-home");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).selected_range()),
        line10_start..mid_cursor
    );
    assert_eq!(history_probe(&app, vcx), initial_probe);

    set_composer(&app, vcx, &draft, mid_cursor, true);
    vcx.simulate_keystrokes("shift-end");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).selected_range()),
        mid_cursor..line10_end
    );
    assert_eq!(history_probe(&app, vcx), initial_probe);

    set_composer(&app, vcx, &draft, mid_cursor, true);
    vcx.simulate_keystrokes("pageup");
    frames(vcx);
    let after_page_up = app.read_with(vcx, |app, cx| app.composer.read(cx).cursor());
    assert!(
        after_page_up < line10_start,
        "{after_page_up} < {line10_start}"
    );
    assert_eq!(history_probe(&app, vcx), initial_probe);

    set_composer(&app, vcx, &draft, 2, true);
    vcx.simulate_keystrokes("pagedown");
    frames(vcx);
    let after_page_down = app.read_with(vcx, |app, cx| app.composer.read(cx).cursor());
    assert!(after_page_down > lines[0].len() + 1, "{after_page_down}");
    assert_eq!(history_probe(&app, vcx), initial_probe);

    set_composer(&app, vcx, &draft, mid_cursor, true);
    vcx.simulate_keystrokes("shift-pageup");
    frames(vcx);
    let sel_up = app.read_with(vcx, |app, cx| app.composer.read(cx).selected_range());
    assert!(
        sel_up.start < line10_start && sel_up.end == mid_cursor,
        "{sel_up:?}"
    );
    assert_eq!(history_probe(&app, vcx), initial_probe);

    set_composer(&app, vcx, &draft, mid_cursor, true);
    vcx.simulate_keystrokes("shift-pagedown");
    frames(vcx);
    let sel_down = app.read_with(vcx, |app, cx| app.composer.read(cx).selected_range());
    assert!(
        sel_down.start == mid_cursor && sel_down.end > line10_end,
        "{sel_down:?}"
    );
    assert_eq!(history_probe(&app, vcx), initial_probe);
}

#[gpui_kit::test]
fn edit_message_mode_keeps_navigation_keys_in_editor(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_scrollable_chat(cx);
    let vcx = &mut vcx;
    let pre_probe = scroll_history_middle(&app, vcx);

    let edit_text = "edited message draft";
    let edit = ComposerEdit::from_own_content(
        CHAT_A,
        MessageId(1_050),
        true,
        false,
        &MessageContent::Text(edit_text.into()),
    )
    .expect("editable message");
    app.update_in(vcx, |app, window, cx| {
        app.chat_ui.enter_edit(edit, String::new(), None);
        app.composer.update(cx, |input, cx| {
            input.set_value(edit_text, window, cx);
            input.set_selections(vec![(7..7, false)], cx);
            input.focus(window, cx);
        });
        cx.notify();
    });
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.chat_ui.is_editing()));
    let initial_probe = history_probe(&app, vcx);
    assert_eq!(initial_probe.0, pre_probe.0);

    vcx.simulate_keystrokes("home");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).cursor()),
        0
    );
    assert_eq!(history_probe(&app, vcx), initial_probe);

    vcx.simulate_keystrokes("end");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).cursor()),
        edit_text.len()
    );
    assert_eq!(history_probe(&app, vcx), initial_probe);

    vcx.simulate_keystrokes("shift-home");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).selected_range()),
        0..edit_text.len()
    );
    assert_eq!(history_probe(&app, vcx), initial_probe);

    app.update(vcx, |app, cx| {
        app.composer.update(cx, |input, cx| {
            input.set_selections(vec![(7..7, false)], cx)
        });
    });
    vcx.simulate_keystrokes("shift-end");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).selected_range()),
        7..edit_text.len()
    );
    assert_eq!(history_probe(&app, vcx), initial_probe);

    app.update(vcx, |app, cx| {
        app.composer.update(cx, |input, cx| {
            input.set_selections(vec![(7..7, false)], cx)
        });
    });
    vcx.simulate_keystrokes("pageup");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).cursor()),
        0
    );
    vcx.simulate_keystrokes("pagedown");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).cursor()),
        edit_text.len()
    );
    assert_eq!(history_probe(&app, vcx), initial_probe);
    assert!(app.read_with(vcx, |app, _| app.chat_ui.is_editing()));
}

#[gpui_kit::test]
fn focused_composer_empty_and_edge_page_keys_match_tdesktop(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_scrollable_chat(cx);
    let vcx = &mut vcx;
    let probe0 = scroll_history_middle(&app, vcx);

    // Empty focused composer: Home/End stay in composer, PageUp/PageDown scroll history.
    set_composer(&app, vcx, "", 0, true);
    vcx.simulate_keystrokes("home");
    frames(vcx);
    assert_eq!(history_probe(&app, vcx), probe0);
    vcx.simulate_keystrokes("end");
    frames(vcx);
    assert_eq!(history_probe(&app, vcx), probe0);

    vcx.simulate_keystrokes("pageup");
    frames(vcx);
    let after_up = history_probe(&app, vcx);
    assert!(
        after_up.0 < probe0.0,
        "after_up={after_up:?} probe0={probe0:?}"
    );

    vcx.simulate_keystrokes("pagedown");
    frames(vcx);
    let after_down = history_probe(&app, vcx);
    assert!(
        after_down.0 > after_up.0,
        "after_down={after_down:?} after_up={after_up:?}"
    );

    // Non-empty single-line draft with caret at end: 1st PageUp goes to 0, 2nd PageUp scrolls history.
    let probe1 = scroll_history_middle(&app, vcx);
    let text = "hello world";
    set_composer(&app, vcx, text, text.len(), true);

    vcx.simulate_keystrokes("pageup");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).cursor()),
        0
    );
    assert_eq!(history_probe(&app, vcx), probe1);

    vcx.simulate_keystrokes("pageup");
    frames(vcx);
    let after_edge_up = history_probe(&app, vcx);
    assert!(
        after_edge_up.0 < probe1.0,
        "after_edge_up={after_edge_up:?} probe1={probe1:?}"
    );

    // Caret at 0: 1st PageDown goes to end, 2nd PageDown scrolls history.
    let probe2 = scroll_history_middle(&app, vcx);
    set_composer(&app, vcx, text, 0, true);

    vcx.simulate_keystrokes("pagedown");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).cursor()),
        text.len()
    );
    assert_eq!(history_probe(&app, vcx), probe2);

    vcx.simulate_keystrokes("pagedown");
    frames(vcx);
    let after_edge_down = history_probe(&app, vcx);
    assert!(
        after_edge_down.0 > probe2.0,
        "after_edge_down={after_edge_down:?} probe2={probe2:?}"
    );

    // Active selection touching offset 0: PageUp collapses selection in editor instead of scrolling.
    let probe3 = history_probe(&app, vcx);
    set_composer(&app, vcx, text, 5, true);
    vcx.simulate_keystrokes("shift-home");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).selected_range()),
        0..5
    );
    vcx.simulate_keystrokes("pageup");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).selected_range()),
        0..0
    );
    assert_eq!(history_probe(&app, vcx), probe3);
}

#[gpui_kit::test]
fn focused_search_inputs_keep_home_end_and_do_not_scroll_history(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_scrollable_chat(cx);
    let vcx = &mut vcx;
    let probe0 = scroll_history_middle(&app, vcx);

    // Global sidebar search input (`QuillChatSearch > Input`).
    app.update_in(vcx, |app, window, cx| {
        app.open_search_ui(window, cx);
        app.search_ui.input.update(cx, |input, cx| {
            input.set_value("Saved Messages", window, cx);
            input.set_selections(vec![(6..6, false)], cx);
            input.focus(window, cx);
        });
        cx.notify();
    });
    frames(vcx);

    vcx.simulate_keystrokes("home");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.search_ui.input.read(cx).cursor()),
        0
    );
    assert_eq!(history_probe(&app, vcx), probe0);

    vcx.simulate_keystrokes("end");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.search_ui.input.read(cx).cursor()),
        14
    );
    assert_eq!(history_probe(&app, vcx), probe0);

    app.update_in(vcx, |app, _, cx| {
        app.search_ui.input.update(cx, |input, cx| {
            input.set_selections(vec![(6..6, false)], cx)
        });
    });
    vcx.simulate_keystrokes("shift-home");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.search_ui.input.read(cx).selected_range()),
        0..6
    );
    assert_eq!(history_probe(&app, vcx), probe0);

    app.update_in(vcx, |app, _, cx| {
        app.search_ui.input.update(cx, |input, cx| {
            input.set_selections(vec![(6..6, false)], cx)
        });
    });
    vcx.simulate_keystrokes("shift-end");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.search_ui.input.read(cx).selected_range()),
        6..14
    );
    assert_eq!(history_probe(&app, vcx), probe0);

    // Close global search and open in-chat search (`search_ui.chat_input`).
    app.update_in(vcx, |app, window, cx| {
        app.cancel_search(window, cx);
        app.open_chat_search_ui(window, cx);
        app.search_ui.chat_input.update(cx, |input, cx| {
            input.set_value("needle query", window, cx);
            input.set_selections(vec![(6..6, false)], cx);
            input.focus(window, cx);
        });
        cx.notify();
    });
    frames(vcx);
    let probe1 = scroll_history_middle(&app, vcx);

    vcx.simulate_keystrokes("home");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.search_ui.chat_input.read(cx).cursor()),
        0
    );
    assert_eq!(history_probe(&app, vcx), probe1);

    vcx.simulate_keystrokes("end");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.search_ui.chat_input.read(cx).cursor()),
        12
    );
    assert_eq!(history_probe(&app, vcx), probe1);

    vcx.simulate_keystrokes("pageup");
    frames(vcx);
    assert_eq!(history_probe(&app, vcx), probe1);

    vcx.simulate_keystrokes("pagedown");
    frames(vcx);
    assert_eq!(history_probe(&app, vcx), probe1);
}

#[gpui_kit::test]
fn unfocused_editor_preserves_history_home_end_page_scrolling(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_scrollable_chat(cx);
    let vcx = &mut vcx;
    let probe0 = scroll_history_middle(&app, vcx);

    set_composer(&app, vcx, "hello world", 5, false);
    app.update_in(vcx, |app, window, cx| {
        let history_focus = app.message_ui.history_focus.clone();
        window.focus(&history_focus, cx);
        assert!(!app.composer.read(cx).focus_handle(cx).is_focused(window));
    });
    frames(vcx);

    vcx.simulate_keystrokes("pageup");
    frames(vcx);
    let after_up = history_probe(&app, vcx);
    assert!(
        after_up.0 < probe0.0,
        "after_up={after_up:?} probe0={probe0:?}"
    );
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).cursor()),
        5
    );

    vcx.simulate_keystrokes("pagedown");
    frames(vcx);
    let after_down = history_probe(&app, vcx);
    assert!(
        after_down.0 > after_up.0,
        "after_down={after_down:?} after_up={after_up:?}"
    );
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).cursor()),
        5
    );

    vcx.simulate_keystrokes("home");
    frames(vcx);
    let at_top = history_probe(&app, vcx);
    assert_eq!(at_top.0, 0, "at_top={at_top:?}");
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).cursor()),
        5
    );

    vcx.simulate_keystrokes("end");
    frames(vcx);
    let at_bottom = history_probe(&app, vcx);
    let count = app.read_with(vcx, |app, cx| app.history.scroller.read(cx).item_count());
    assert!(
        at_bottom.1 + 1 >= count,
        "at_bottom={at_bottom:?} count={count}"
    );
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).cursor()),
        5
    );
}

/// Give the keyboard to the sidebar button named `label`, as a screen reader
/// would.
fn focus_sidebar_button(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, label: &str) {
    let tree = vcx.update(|window, cx| {
        window.set_a11y_forced(true);
        window.draw(cx).clear(cx);
        window.a11y_tree_snapshot().expect("a11y tree")
    });
    let id = tree
        .nodes
        .iter()
        .find(|node| node.label.as_deref() == Some(label))
        .expect("sidebar button")
        .id;
    vcx.update(|window, cx| {
        window.simulate_a11y_action(id, AccessibleAction::Focus, None, cx);
    });
    frames(vcx);
    assert!(vcx.update(|window, cx| {
        let sidebar = &app.read(cx).focus_sidebar;
        sidebar.contains_focused(window, cx) && !sidebar.is_focused(window)
    }));
}

/// A sidebar button has no use for Home, End, Up or Down: they stay with the
/// open chat.
#[gpui_kit::test]
fn sidebar_button_focus_leaves_navigation_keys_to_the_chat(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_scrollable_chat(cx);
    let vcx = &mut vcx;
    let start = scroll_history_middle(&app, vcx);
    let button = tr(keys::Q_CHATLIST_MANAGE_CHAT_FOLDERS);
    focus_sidebar_button(&app, vcx, button);

    vcx.simulate_keystrokes("end");
    frames(vcx);
    assert!(
        history_probe(&app, vcx).1 > start.1,
        "End must scroll the chat"
    );

    vcx.simulate_keystrokes("home");
    frames(vcx);
    assert!(
        history_probe(&app, vcx).0 < start.0,
        "Home must scroll the chat"
    );

    app.update_in(vcx, |app, window, cx| {
        assert!(app.toggle_focused_selection_by_key(window, cx));
    });
    frames(vcx);
    let selected_row = app.read_with(vcx, |app, _| app.chat_ui.focus.row());
    focus_sidebar_button(&app, vcx, button);
    vcx.simulate_keystrokes("up");
    frames(vcx);
    assert_ne!(
        app.read_with(vcx, |app, _| app.chat_ui.focus.row()),
        selected_row,
        "Up must move the selection focus"
    );
}

/// `#search-tabs` keeps `Home`/`End` for roving tabs instead of scrolling the
/// chat, and `Backspace` at byte 0 of `#sidebar-search-field` never triggers
/// multi-select message deletion.
#[gpui_kit::test]
fn search_tabs_home_end_and_empty_search_backspace_do_not_leak_to_chat(cx: &mut TestAppContext) {
    use gpui_kit::accesskit::Role;
    use gpui_kit::component::WindowExt as _;
    let (app, mut vcx) = open_scrollable_chat(cx);
    let vcx = &mut vcx;
    let start = scroll_history_middle(&app, vcx);

    app.update_in(vcx, |app, window, cx| app.open_search_ui(window, cx));
    frames(vcx);

    let snapshot = |vcx: &mut VisualTestContext| {
        vcx.update(|window, cx| {
            window.set_a11y_forced(true);
            window.draw(cx).clear(cx);
            window.a11y_tree_snapshot().expect("a11y snapshot")
        })
    };
    let focused_tab = |tree: &gpui_kit::A11yTreeSnapshot| {
        let id = tree.focus?;
        tree.nodes
            .iter()
            .find(|n| n.id == id && n.role == Role::Tab)
            .and_then(|n| n.label.clone())
    };

    let tree = snapshot(vcx);
    let tablist = tree
        .nodes
        .iter()
        .find(|n| n.role == Role::TabList && n.label.as_deref() == Some("Search categories"))
        .expect("Search categories TabList");
    let chats_tab = tablist
        .children
        .iter()
        .find_map(|id| {
            tree.nodes
                .iter()
                .find(|n| n.id == *id && n.role == Role::Tab && n.label.as_deref() == Some("Chats"))
        })
        .expect("Chats tab inside Search categories")
        .id;
    vcx.update(|window, cx| {
        window.simulate_a11y_action(chats_tab, AccessibleAction::Focus, None, cx);
    });
    frames(vcx);

    vcx.simulate_keystrokes("end");
    frames(vcx);
    assert_eq!(
        history_probe(&app, vcx),
        start,
        "End on #search-tabs must not scroll chat"
    );
    assert_ne!(focused_tab(&snapshot(vcx)).as_deref(), Some("Chats"));

    vcx.simulate_keystrokes("home");
    frames(vcx);
    assert_eq!(
        history_probe(&app, vcx),
        start,
        "Home on #search-tabs must not scroll chat"
    );
    assert_eq!(focused_tab(&snapshot(vcx)).as_deref(), Some("Chats"));

    // Select a message in the open chat, focus the empty search field, and
    // press Backspace at byte 0: must not open the message-delete dialog.
    app.update_in(vcx, |app, window, cx| {
        assert!(app.toggle_focused_selection_by_key(window, cx));
        app.search_ui
            .input
            .update(cx, |input, cx| input.focus(window, cx));
    });
    frames(vcx);
    vcx.simulate_keystrokes("backspace");
    frames(vcx);
    assert!(
        !vcx.update(|window, cx| window.has_active_dialog(cx)),
        "Backspace in empty #sidebar-search-field must not open delete-selection dialog"
    );
}
