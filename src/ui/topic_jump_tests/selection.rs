//! Selecting and copying message text with the pointer (issue 1689), in the
//! real window over a forum topic.
use super::*;
use gpui_kit::{Modifiers, MouseButton, Pixels, Point, point};

const MSG: i64 = 5_000;

fn formatted(id: i64, outgoing: bool, text: &str, entities: &[(&str, &str)]) -> Value {
    let entities: Vec<Value> = entities
        .iter()
        .map(|(part, kind)| {
            let at = text.find(part).expect("part in text");
            let offset = text.get(..at).unwrap_or_default().encode_utf16().count();
            json!({"@type": "textEntity", "offset": offset,
                "length": part.encode_utf16().count(), "type": {"@type": kind}})
        })
        .collect();
    let mut message = message(id);
    message["is_outgoing"] = json!(outgoing);
    message["topic_id"] = json!({"@type": "messageTopicForum", "forum_topic_id": TALK});
    message["content"] = json!({"@type": "messageText",
        "text": {"@type": "formattedText", "text": text, "entities": entities}});
    message
}

fn open_talk(cx: &mut TestAppContext, messages: Vec<Value>) -> Forum {
    let mut forum = Forum::new(cx);
    forum.still();
    forum.open_forum();
    forum.open_topic(TALK);
    for message in messages {
        forum.take(json!({"@type": "updateNewMessage", "message": message}));
    }
    forum.serve();
    forum.settle();
    forum
}

impl Forum {
    /// No interface animations: a new row would otherwise rise into place
    /// on the wall clock.
    fn still(&mut self) {
        quill::power_saving::isolate_for_tests();
        quill::power_saving::set(quill::power_saving::Flag::Animations.bit());
        self.vcx.update(|_, cx| cx.set_reduce_motion(true));
    }

    /// Redraw until no row of the history moves any more: the list reaches
    /// its end over several frames.
    fn settle(&mut self) {
        let mut before = Vec::new();
        for _ in 0..20 {
            self.vcx.update(|window, _| window.refresh());
            self.serve();
            let now = self
                .app
                .read_with(&self.vcx, |app, _| app.history.hit_rows.borrow().clone());
            if now == before {
                return;
            }
            before = now;
        }
        panic!("the history never settled");
    }

    /// The box of the element drawn under `id`.
    fn boxed(&mut self, id: String) -> gpui_kit::Bounds<Pixels> {
        self.serve();
        let id: &'static str = id.leak();
        self.vcx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("`{id}` is not on screen"))
    }

    /// The box of paragraph `run` of message `id`.
    fn paragraph(&mut self, id: i64, run: usize) -> gpui_kit::Bounds<Pixels> {
        self.boxed(format!("msg-par-{id}-0-{run}"))
    }

    fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>) {
        let none = Modifiers::none();
        self.vcx.simulate_mouse_move(from, None, none);
        self.vcx.simulate_mouse_down(from, MouseButton::Left, none);
        self.vcx.simulate_mouse_move(to, MouseButton::Left, none);
        self.vcx.simulate_mouse_up(to, MouseButton::Left, none);
        self.serve();
    }

    /// The platform's copy key, and what reached the clipboard.
    fn copied(&mut self) -> Option<String> {
        self.vcx
            .update(|_, cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("-".into())));
        self.vcx.simulate_keystrokes("secondary-c");
        self.vcx
            .update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
            .filter(|text| text != "-")
    }
}

fn start_of(bounds: gpui_kit::Bounds<Pixels>) -> Point<Pixels> {
    point(bounds.left() + px(1.), bounds.top() + px(6.))
}

fn end_of(bounds: gpui_kit::Bounds<Pixels>) -> Point<Pixels> {
    point(bounds.right() - px(1.), bounds.bottom() - px(6.))
}

const CODE: &str = "let a = 1;\nlet b = 2;";
const TEXT: &str = "intro line\nsecond line here\nlet a = 1;\nlet b = 2;\nafter the code";

fn code_message(id: i64, outgoing: bool) -> Value {
    let mut message = formatted(id, outgoing, TEXT, &[(CODE, "textEntityTypePre")]);
    message["content"]["text"]["entities"][0]["type"] =
        json!({"@type": "textEntityTypePreCode", "language": "rust"});
    message
}

impl Forum {
    fn pre(&mut self, id: i64) -> gpui_kit::Bounds<Pixels> {
        self.boxed(format!("msg-pre-{}-{id}-0-1", FORUM.0))
    }

    fn click_at(&mut self, at: Point<Pixels>) {
        self.vcx.simulate_click(at, Modifiers::none());
        self.serve();
    }

    fn selected_messages(&mut self) -> Vec<i64> {
        self.app.read_with(&self.vcx, |app, _| {
            app.forward_draft()
                .map(|draft| draft.message_ids.iter().map(|id| id.0).collect())
                .unwrap_or_default()
        })
    }
}

/// The code of the block: under the language line, clear of the copy button.
fn code_ends(pre: gpui_kit::Bounds<Pixels>) -> (Point<Pixels>, Point<Pixels>) {
    (
        point(pre.left() + px(9.), pre.bottom() - px(33.)),
        point(pre.right() - px(30.), pre.bottom() - px(8.)),
    )
}

#[gpui_kit::test]
fn a_drag_in_a_code_block_selects_the_code(cx: &mut TestAppContext) {
    for outgoing in [false, true] {
        let mut forum = open_talk(cx, vec![code_message(MSG, outgoing)]);
        let (from, to) = code_ends(forum.pre(MSG));
        forum.drag(from, to);
        assert_eq!(forum.copied().as_deref(), Some(CODE), "own: {outgoing}");
    }
}

#[gpui_kit::test]
fn a_drag_from_the_text_into_a_code_block_takes_both(cx: &mut TestAppContext) {
    let mut forum = open_talk(cx, vec![code_message(MSG, false)]);
    let first = forum.paragraph(MSG, 0);
    let last = forum.paragraph(MSG, 2);
    forum.drag(start_of(first), end_of(last));
    assert_eq!(forum.copied().as_deref(), Some(TEXT));
}

#[gpui_kit::test]
fn a_click_on_the_language_of_a_code_block_copies_it(cx: &mut TestAppContext) {
    let mut forum = open_talk(cx, vec![code_message(MSG, false)]);
    let pre = forum.pre(MSG);
    forum
        .vcx
        .update(|_, cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("-".into())));
    forum.click_at(point(pre.left() + px(14.), pre.top() + px(10.)));
    let copied = forum
        .vcx
        .update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some(CODE));
}

fn two_messages(cx: &mut TestAppContext, outgoing: bool) -> Forum {
    open_talk(
        cx,
        vec![
            formatted(MSG, outgoing, "the first message", &[]),
            formatted(MSG + 1, outgoing, "the second message", &[]),
        ],
    )
}

#[gpui_kit::test]
fn a_text_drag_into_the_next_message_selects_both_messages(cx: &mut TestAppContext) {
    for outgoing in [false, true] {
        let mut forum = two_messages(cx, outgoing);
        let first = forum.paragraph(MSG, 0);
        let second = forum.paragraph(MSG + 1, 0);
        // A real pointer crosses its own message on the way out.
        let none = Modifiers::none();
        let from = start_of(first);
        forum.vcx.simulate_mouse_move(from, None, none);
        forum.vcx.simulate_mouse_down(from, MouseButton::Left, none);
        for to in [end_of(first), end_of(second)] {
            forum.vcx.simulate_mouse_move(to, MouseButton::Left, none);
            forum.serve();
        }
        forum
            .vcx
            .simulate_mouse_up(end_of(second), MouseButton::Left, none);
        forum.serve();
        assert_eq!(forum.selected_messages(), [MSG, MSG + 1], "own: {outgoing}");
    }
}

#[gpui_kit::test]
fn a_text_drag_that_comes_back_to_its_message_keeps_the_text(cx: &mut TestAppContext) {
    let mut forum = two_messages(cx, false);
    let first = forum.paragraph(MSG, 0);
    let second = forum.paragraph(MSG + 1, 0);
    let none = Modifiers::none();
    let from = start_of(first);
    forum.vcx.simulate_mouse_move(from, None, none);
    forum.vcx.simulate_mouse_down(from, MouseButton::Left, none);
    for to in [end_of(first), end_of(second), end_of(first)] {
        forum.vcx.simulate_mouse_move(to, MouseButton::Left, none);
        forum.serve();
    }
    forum
        .vcx
        .simulate_mouse_up(end_of(first), MouseButton::Left, none);
    forum.serve();
    assert_eq!(forum.selected_messages(), Vec::<i64>::new());
    assert_eq!(forum.copied().as_deref(), Some("the first message"));
}

#[gpui_kit::test]
fn a_chat_window_selects_code_and_across_messages(cx: &mut TestAppContext) {
    // The forum read as one list: a chat window shows it.
    let mut forum = Forum::viewed(cx, false);
    forum.still();
    forum.open_forum();
    for message in [
        code_message(MSG, false),
        formatted(MSG + 1, false, "the second message", &[]),
    ] {
        forum.take(json!({"@type": "updateNewMessage", "message": message}));
    }
    forum.serve();
    let main = forum.vcx.update(|window, _| window.window_handle());
    forum.update(|app, window, cx| app.open_chat_in_new_window(FORUM, window, cx));
    let other = forum
        .vcx
        .windows()
        .into_iter()
        .find(|window| window.window_id() != main.window_id())
        .expect("the chat window");
    forum.vcx = VisualTestContext::from_window(other, &forum.vcx);
    forum.vcx.update(|window, _| window.activate_window());
    forum.settle();
    let (from, to) = code_ends(forum.pre(MSG));
    forum.drag(from, to);
    assert_eq!(forum.copied().as_deref(), Some(CODE));
    // Off the code, to drop that selection, then across the two messages.
    let code_paragraph = forum.paragraph(MSG, 0);
    forum.click_at(start_of(code_paragraph));
    let second = forum.paragraph(MSG + 1, 0);
    let none = Modifiers::none();
    let from = start_of(code_paragraph);
    forum.vcx.simulate_mouse_down(from, MouseButton::Left, none);
    for to in [end_of(code_paragraph), end_of(second)] {
        forum.vcx.simulate_mouse_move(to, MouseButton::Left, none);
        forum.serve();
    }
    forum
        .vcx
        .simulate_mouse_up(end_of(second), MouseButton::Left, none);
    forum.serve();
    let copied = forum.copied().expect("the messages");
    assert!(
        copied.contains("let a = 1;") && copied.contains("the second message"),
        "{copied}"
    );
}

/// What works already stays: a line, a quote, a link and inline code.
#[gpui_kit::test]
fn a_drag_selects_formatted_text_and_a_click_on_inline_code_copies(cx: &mut TestAppContext) {
    let text = "see example.org and `x = 1` now";
    let mut forum = open_talk(
        cx,
        vec![
            formatted(
                MSG,
                false,
                text,
                &[
                    ("example.org", "textEntityTypeUrl"),
                    ("`x = 1`", "textEntityTypeCode"),
                ],
            ),
            formatted(
                MSG + 1,
                true,
                "quoted words",
                &[("quoted words", "textEntityTypeBlockQuote")],
            ),
        ],
    );
    let line = forum.paragraph(MSG, 0);
    forum.drag(start_of(line), end_of(line));
    assert_eq!(forum.copied().as_deref(), Some(text));
    let quote = forum.paragraph(MSG + 1, 0);
    forum.drag(start_of(quote), end_of(quote));
    assert_eq!(forum.copied().as_deref(), Some("quoted words"));
}

#[gpui_kit::test]
fn a_copy_keeps_the_blank_lines_around_quotes_and_code(cx: &mut TestAppContext) {
    let text = "intro\n\nquoted\n\nlet a = 1;\n\nafter";
    let mut forum = open_talk(
        cx,
        vec![formatted(
            MSG,
            false,
            text,
            &[
                ("quoted", "textEntityTypeBlockQuote"),
                ("let a = 1;", "textEntityTypePre"),
            ],
        )],
    );
    // Runs: intro, quote, the gap, code, the rest.
    let first = forum.paragraph(MSG, 0);
    let last = forum.paragraph(MSG, 4);
    forum.drag(start_of(first), end_of(last));
    assert_eq!(forum.copied().as_deref(), Some(text));
}

#[gpui_kit::test]
fn a_copy_across_the_blocks_of_a_rich_message_reads_in_order(cx: &mut TestAppContext) {
    let words = ["one", "two", "three", "four", "five", "six"];
    let blocks: Vec<Value> = words
        .iter()
        .map(|word| {
            json!({"@type": "pageBlockParagraph",
                "text": {"@type": "richTextPlain", "text": word}})
        })
        .collect();
    let mut rich = formatted(MSG, false, "x", &[]);
    rich["content"] = json!({"@type": "messageRichMessage",
        "message": {"@type": "richMessage", "blocks": blocks, "is_full": true}});
    let mut forum = open_talk(cx, vec![rich]);
    let paragraph = |forum: &mut Forum, block: usize| forum.paragraph(MSG, (block + 1) << 40);
    let first = paragraph(&mut forum, 0);
    let last = paragraph(&mut forum, words.len() - 1);
    forum.drag(
        start_of(first),
        point(last.right() - px(1.), last.center().y),
    );
    assert_eq!(forum.copied(), Some(words.join("\n")));
}

impl Forum {
    /// Press at `from` and pass through `path` with the button held.
    fn hold(&mut self, from: Point<Pixels>, path: &[Point<Pixels>]) {
        let none = Modifiers::none();
        self.vcx.simulate_mouse_move(from, None, none);
        self.vcx.simulate_mouse_down(from, MouseButton::Left, none);
        for to in path {
            self.vcx.simulate_mouse_move(*to, MouseButton::Left, none);
            self.serve();
        }
    }

    fn release(&mut self, at: Point<Pixels>) {
        self.vcx
            .simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        self.serve();
    }

    /// The top message row wholly or partly on screen.
    fn top_message(&mut self) -> i64 {
        self.app.read_with(&self.vcx, |app, cx| {
            let top = app
                .history
                .scroller
                .read(cx)
                .visible_scroll_top()
                .map_or(0, |top| top.item_ix);
            app.history
                .rows
                .iter()
                .skip(top)
                .find_map(|row| row.first_id())
                .map_or(0, |id| id.0)
        })
    }
}

/// A point beside the bubble of the paragraph `of`, on its row.
fn beside(of: gpui_kit::Bounds<Pixels>) -> Point<Pixels> {
    point(of.right() + px(300.), of.center().y)
}

#[gpui_kit::test]
fn a_drag_held_past_the_top_scrolls_and_selects(cx: &mut TestAppContext) {
    for from_text in [true, false] {
        let mut forum = two_messages(cx, false);
        let second = forum.paragraph(MSG + 1, 0);
        // The words, not the time beside them (that picks the message up).
        let from = if from_text {
            start_of(second)
        } else {
            beside(second)
        };
        let shown = forum.top_message();
        // Above the history, over its header.
        let past = point(from.x, px(120.));
        forum.hold(from, &[past]);
        for _ in 0..40 {
            forum
                .vcx
                .executor()
                .advance_clock(std::time::Duration::from_millis(15));
            forum.serve();
        }
        forum.release(past);
        let selected = forum.selected_messages();
        assert!(
            selected.contains(&(MSG + 1)),
            "text {from_text}: {selected:?}"
        );
        assert!(
            selected.first().is_some_and(|id| *id < shown),
            "text {from_text}: scrolled from {shown}: {selected:?}"
        );
    }
}

#[gpui_kit::test]
fn a_drag_from_beside_a_message_keeps_it_when_it_comes_back(cx: &mut TestAppContext) {
    let mut forum = two_messages(cx, false);
    let first = forum.paragraph(MSG, 0);
    let second = forum.paragraph(MSG + 1, 0);
    let from = beside(first);
    // Over the next message's text, and back beside the first.
    forum.hold(from, &[second.center(), end_of(second), from]);
    forum.release(from);
    assert_eq!(forum.selected_messages(), [MSG]);
}

#[gpui_kit::test]
fn a_drag_ends_when_the_view_changes_under_it(cx: &mut TestAppContext) {
    let mut forum = two_messages(cx, false);
    let first = forum.paragraph(MSG, 0);
    let second = forum.paragraph(MSG + 1, 0);
    forum.hold(beside(first), &[beside(second)]);
    forum.open_topic(PHOTOS);
    let selecting = forum
        .app
        .read_with(&forum.vcx, |app, _| app.selection_visible_in(FORUM));
    assert!(!selecting, "the new view is in selection mode");
    forum.release(beside(second));
    assert_eq!(forum.selected_messages(), Vec::<i64>::new());
}
