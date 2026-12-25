//! Editing a message keeps its formatting (issue 1689): through the real
//! window over a live driver whose `tdjson` only records, so the request
//! checked is the one TDLib would get. Needs the `demo-capture` feature.

use crate::ui::app::QuillApp;
use crate::ui::topic_jump_tests::Forum;
use gpui_kit::{Context, Focusable, Window};
use quill::ids::ChatId;
use serde_json::{Value, json};

pub(super) const ALICE: i64 = 5001;

fn entity(offset: usize, length: usize, kind: Value) -> Value {
    json!({"@type": "textEntity", "offset": offset, "length": length, "type": kind})
}

fn kind(name: &str) -> Value {
    json!({"@type": format!("textEntityType{name}")})
}

/// UTF-16 offset and length of `needle` in `text`.
fn span(text: &str, needle: &str) -> (usize, usize) {
    let at = text.find(needle).expect("needle in text");
    let units = |part: &str| part.encode_utf16().count();
    (units(text.get(..at).unwrap_or_default()), units(needle))
}

fn on(text: &str, needle: &str, kind: Value) -> Value {
    let (offset, length) = span(text, needle);
    entity(offset, length, kind)
}

pub(super) fn formatted(text: &str, entities: &[Value]) -> Value {
    json!({"@type": "formattedText", "text": text, "entities": entities})
}

pub(super) struct Chat(pub(super) Forum);

impl Chat {
    /// A private chat on screen holding one own message with `content`.
    pub(super) fn with(cx: &mut gpui_kit::TestAppContext, content: Value) -> Self {
        Self::holding(cx, content, json!({}))
    }

    /// The message is one of an album.
    pub(super) fn in_album(cx: &mut gpui_kit::TestAppContext, content: Value) -> Self {
        Self::holding(cx, content, json!({"media_album_id": "77"}))
    }

    /// The message is still being sent.
    fn pending(cx: &mut gpui_kit::TestAppContext, content: Value) -> Self {
        let extra = json!({"sending_state": {"@type": "messageSendingStatePending"}});
        Self::holding(cx, content, extra)
    }

    pub(super) fn message_json(&self, id: i64, content: Value) -> Value {
        json!({"@type": "message", "id": id, "chat_id": ALICE, "is_outgoing": true,
            "date": 1_790_000_000,
            "sender_id": {"@type": "messageSenderUser", "user_id": 1},
            "content": content})
    }

    fn message(&mut self, id: i64, content: Value) {
        let message = self.message_json(id, content);
        self.0
            .take(json!({"@type": "updateNewMessage", "message": message}));
    }

    fn holding(cx: &mut gpui_kit::TestAppContext, content: Value, extra: Value) -> Self {
        let private = json!({"@type": "chatTypePrivate", "user_id": ALICE});
        Self::of_type(cx, private, content, extra)
    }

    /// The chat on screen is of `chat_type`, with `ALICE`'s id.
    fn of_type(
        cx: &mut gpui_kit::TestAppContext,
        chat_type: Value,
        content: Value,
        extra: Value,
    ) -> Self {
        let mut forum = Forum::new(cx);
        forum.take(
            json!({"@type": "updateUser", "user": {"@type": "user", "id": ALICE,
            "first_name": "Alice", "last_name": "", "type": {"@type": "userTypeRegular"}}}),
        );
        forum.take(
            json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": ALICE,
            "title": "Alice", "unread_count": 0,
            "type": chat_type,
            "permissions": {"@type": "chatPermissions", "can_send_basic_messages": true},
            "positions": [{"@type": "chatPosition", "list": {"@type": "chatListMain"},
                "order": "99", "is_pinned": false}]}}),
        );
        forum.app.update_in(&mut forum.vcx, |app, window, cx| {
            app.select_listed_chat(ChatId(ALICE), window, cx)
        });
        forum.vcx.run_until_parked();
        let mut chat = Self(forum);
        let mut message = chat.message_json(1_048_576, content);
        if let (Some(message), Some(extra)) = (message.as_object_mut(), extra.as_object()) {
            message.extend(extra.clone());
        }
        chat.0
            .take(json!({"@type": "updateNewMessage", "message": message}));
        chat
    }

    fn text(cx: &mut gpui_kit::TestAppContext, text: &str, entities: &[Value]) -> Self {
        Self::with(
            cx,
            json!({"@type": "messageText", "text": formatted(text, entities)}),
        )
    }

    pub(super) fn act(
        &mut self,
        act: impl FnOnce(&mut QuillApp, &mut Window, &mut Context<QuillApp>),
    ) {
        self.0.app.update_in(&mut self.0.vcx, |app, window, cx| {
            act(app, window, cx);
            cx.notify();
        });
        self.0.vcx.run_until_parked();
    }

    pub(super) fn edit(&mut self) {
        self.act(|app, window, cx| {
            let edit = app
                .session()
                .and_then(|s| s.last_editable_message(ChatId(ALICE)))
                .expect("an own message to edit");
            app.begin_edit(edit, window, cx);
        });
    }

    pub(super) fn keys(&mut self, keys: &str) {
        self.0.vcx.simulate_keystrokes(keys);
        self.0.vcx.run_until_parked();
    }

    pub(super) fn field(&mut self) -> String {
        self.0.app.read_with(&self.0.vcx, |app, cx| {
            app.composer.read(cx).value().to_string()
        })
    }

    /// The `formattedText` of the last edit request.
    fn sent_edit(&mut self) -> Value {
        let sent = self.0.sent();
        let request = sent
            .iter()
            .rev()
            .find(|r| {
                r["@type"]
                    .as_str()
                    .is_some_and(|t| t.starts_with("editMessage"))
            })
            .expect("an edit was sent");
        if request["@type"] == "editMessageText" {
            request["input_message_content"]["text"].clone()
        } else {
            request["caption"].clone()
        }
    }
}

/// `text` and entities as compared: order of the entities does not matter.
fn canonical(formatted: &Value) -> (String, Vec<String>) {
    let text = formatted["text"].as_str().unwrap_or_default().to_string();
    let mut entities: Vec<String> = formatted["entities"]
        .as_array()
        .map(|list| {
            list.iter()
                .map(|e| {
                    let mut kind = e["type"].clone();
                    // A null format and no format are the same to TDLib.
                    if kind["formatting_type"].is_null()
                        && let Some(map) = kind.as_object_mut()
                    {
                        map.remove("formatting_type");
                    }
                    format!("{:05} {:05} {kind}", e["offset"], e["length"])
                })
                .collect()
        })
        .unwrap_or_default();
    entities.sort();
    (text, entities)
}

/// Open the edit, save without touching it: the same text and entities.
fn round_trip(cx: &mut gpui_kit::TestAppContext, text: &str, entities: &[Value]) {
    let mut chat = Chat::text(cx, text, entities);
    chat.edit();
    assert_eq!(chat.field(), text, "the field shows the text, no markers");
    chat.keys("enter");
    assert_eq!(
        canonical(&chat.sent_edit()),
        canonical(&formatted(text, entities))
    );
}

/// The reporter's message: strikethrough and underline, edited, one word added.
#[gpui_kit::test]
fn adding_a_word_keeps_the_reporters_formatting(cx: &mut gpui_kit::TestAppContext) {
    let text = "format codes test";
    let entities = [
        on(text, "format", kind("Strikethrough")),
        on(text, "codes", kind("Underline")),
    ];
    let mut chat = Chat::text(cx, text, &entities);
    chat.edit();
    chat.keys("space m o r e enter");
    let mut after = formatted("format codes test more", &[]);
    after["entities"] = json!(entities);
    assert_eq!(canonical(&chat.sent_edit()), canonical(&after));
}

macro_rules! kinds {
    ($($test:ident: $text:expr, $entities:expr;)*) => {$(
        #[gpui_kit::test]
        fn $test(cx: &mut gpui_kit::TestAppContext) {
            let text: &str = $text;
            let build: fn(&str) -> Vec<Value> = $entities;
            round_trip(cx, text, &build(text));
        }
    )*};
}

kinds! {
    bold: "a bold word", |t| vec![on(t, "bold", kind("Bold"))];
    italic: "an italic word", |t| vec![on(t, "italic", kind("Italic"))];
    underline: "an under word", |t| vec![on(t, "under", kind("Underline"))];
    strikethrough: "a struck word", |t| vec![on(t, "struck", kind("Strikethrough"))];
    spoiler: "a hidden word", |t| vec![on(t, "hidden", kind("Spoiler"))];
    inline_code: "run ls now", |t| vec![on(t, "ls", kind("Code"))];
    code_block: "see\nlet a = 1;\nend", |t| vec![on(t, "let a = 1;", kind("Pre"))];
    code_block_with_language: "see\nfn a() {}\nend", |t| vec![on(t, "fn a() {}",
        json!({"@type": "textEntityTypePreCode", "language": "rust"}))];
    quote: "intro\nquoted line\nafter", |t| vec![on(t, "quoted line", kind("BlockQuote"))];
    expandable_quote: "intro\nfirst\nsecond\nafter",
        |t| vec![on(t, "first\nsecond", kind("ExpandableBlockQuote"))];
    quotes_on_adjacent_lines: "one\ntwo", |t| vec![
        on(t, "one", kind("BlockQuote")), on(t, "two", kind("BlockQuote"))];
    quote_from_mid_line: "say this now", |t| vec![on(t, "this", kind("BlockQuote"))];
    text_link: "see the site today", |t| vec![on(t, "the site",
        json!({"@type": "textEntityTypeTextUrl", "url": "https://example.com/a_(b)"}))];
    mention_by_user_id: "hi Bob there", |t| vec![on(t, "Bob",
        json!({"@type": "textEntityTypeMentionName", "user_id": 42}))];
    custom_emoji: "nice 😀 one", |t| vec![on(t, "😀",
        json!({"@type": "textEntityTypeCustomEmoji", "custom_emoji_id": "5368324170671202286"}))];
    date: "meet at noon ok", |t| vec![on(t, "noon",
        json!({"@type": "textEntityTypeDateTime", "unix_time": 1_800_000_000,
            "formatting_type": null}))];
    relative_date: "meet at noon ok", |t| vec![on(t, "noon",
        json!({"@type": "textEntityTypeDateTime", "unix_time": 1_800_000_000,
            "formatting_type": {"@type": "dateTimeFormattingTypeRelative"}}))];
    absolute_date: "meet at noon ok", |t| vec![on(t, "noon",
        json!({"@type": "textEntityTypeDateTime", "unix_time": 1_800_000_000,
            "formatting_type": {"@type": "dateTimeFormattingTypeAbsolute",
                "time_precision": {"@type": "dateTimePartPrecisionShort"},
                "date_precision": {"@type": "dateTimePartPrecisionLong"},
                "show_day_of_week": true}}))];
    nested: "all bold and italic here", |t| vec![
        on(t, "bold and italic", kind("Bold")), on(t, "and", kind("Italic"))];
    overlapping: "one two three", |t| vec![
        on(t, "one two", kind("Bold")), on(t, "two three", kind("Italic"))];
    touching: "boldital", |t| vec![
        on(t, "bold", kind("Bold")), on(t, "ital", kind("Italic"))];
    across_lines: "first line\nsecond line", |t| vec![
        on(t, "line\nsecond", kind("Bold")),
        on(t, "first line\nsecond line", kind("Spoiler"))];
    link_across_lines: "a\nb", |t| vec![on(t, "a\nb",
        json!({"@type": "textEntityTypeTextUrl", "url": "https://example.com/"}))];
    bold_inside_a_quote_and_a_link: "quoted bold link", |t| vec![
        on(t, "quoted bold link", kind("BlockQuote")),
        on(t, "bold", kind("Bold")),
        on(t, "link", json!({"@type": "textEntityTypeTextUrl", "url": "https://e.com/"}))];
    after_characters_outside_the_bmp: "🇮🇱 👨‍👩‍👧 𝔸 then bold",
        |t| vec![on(t, "then", kind("Italic")), on(t, "bold", kind("Bold"))];
    literal_markers: "**a** `x` [b](c) __d__ ~~e~~ ||f|| > g", |_| vec![];
    literal_markers_beside_real_ones: "**a** and real", |t| vec![on(t, "real", kind("Bold"))];
    literal_markers_inside_code: "**a** [b](c)", |t| vec![on(t, "**a** [b](c)", kind("Code"))];
    literal_quote_marker_at_a_line_start: "> not a quote\n```\nnot code\n```", |_| vec![];
}

const TEXT: &str = "a bold word";

fn bold_text() -> [Value; 1] {
    [on(TEXT, "bold", kind("Bold"))]
}

fn file(id: i64) -> Value {
    json!({"@type": "file", "id": id, "size": 24, "expected_size": 24,
        "local": {"@type": "localFile", "path": "", "can_be_downloaded": true,
            "is_downloading_active": false, "is_downloading_completed": false},
        "remote": {"@type": "remoteFile", "id": "", "unique_id": format!("u{id}")}})
}

/// Media content of `what` with the bold caption.
fn media(what: &str) -> Value {
    let caption = formatted(TEXT, &bold_text());
    let body = match what {
        "Photo" => json!({"@type": "photo", "sizes": [{"@type": "photoSize", "type": "x",
            "width": 800, "height": 600, "photo": file(1)}]}),
        "Video" => json!({"@type": "video", "duration": 2, "width": 320, "height": 240,
            "file_name": "v.mp4", "mime_type": "video/mp4", "video": file(2)}),
        "Animation" => json!({"@type": "animation", "duration": 2, "width": 320,
            "height": 240, "file_name": "g.mp4", "mime_type": "video/mp4",
            "animation": file(3)}),
        "Document" => json!({"@type": "document", "file_name": "d.pdf",
            "mime_type": "application/pdf", "document": file(4)}),
        "Audio" => json!({"@type": "audio", "duration": 2, "title": "t", "performer": "p",
            "file_name": "a.mp3", "mime_type": "audio/mpeg", "audio": file(5)}),
        _ => json!({"@type": "voiceNote", "duration": 2, "waveform": "",
            "mime_type": "audio/ogg", "voice": file(6)}),
    };
    let (content, key) = match what {
        "Voice" => ("messageVoiceNote".to_string(), "voice_note".to_string()),
        _ => (format!("message{what}"), what.to_lowercase()),
    };
    let mut value = json!({"@type": content, "caption": caption,
        "has_spoiler": false, "is_secret": false});
    value[key] = body;
    value
}

fn assert_bold_kept(formatted_sent: &Value) {
    assert_eq!(
        canonical(formatted_sent),
        canonical(&formatted(TEXT, &bold_text()))
    );
}

#[gpui_kit::test]
fn every_caption_keeps_its_formatting(cx: &mut gpui_kit::TestAppContext) {
    for what in ["Photo", "Video", "Animation", "Document", "Audio", "Voice"] {
        let mut chat = Chat::with(cx, media(what));
        chat.edit();
        assert_eq!(chat.field(), TEXT, "{what}");
        chat.keys("enter");
        assert_bold_kept(&chat.sent_edit());
    }
}

/// An album item is edited like any media message.
#[gpui_kit::test]
fn an_album_items_caption_keeps_its_formatting(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = Chat::in_album(cx, media("Photo"));
    chat.edit();
    assert!(chat.0.app.read_with(&chat.0.vcx, |app, _| {
        app.chat_ui
            .pending_edit()
            .is_some_and(|edit| edit.media_edit.in_album)
    }));
    chat.keys("enter");
    assert_bold_kept(&chat.sent_edit());
}

#[gpui_kit::test]
fn the_up_arrow_opens_the_formatted_text(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = Chat::text(cx, TEXT, &bold_text());
    chat.act(|app, window, cx| {
        let focus = app.composer.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    });
    chat.keys("up");
    assert!(
        chat.0
            .app
            .read_with(&chat.0.vcx, |app, _| app.chat_ui.is_editing())
    );
    chat.keys("enter");
    assert_bold_kept(&chat.sent_edit());
}

/// Switching from one edit to another: the second message's formatting,
/// and the draft typed before comes back afterwards.
#[gpui_kit::test]
fn switching_edits_keeps_each_messages_formatting(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = Chat::text(cx, "other", &[on("other", "other", kind("Italic"))]);
    chat.act(|app, window, cx| {
        let focus = app.composer.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    });
    chat.0.vcx.simulate_input("my draft");
    chat.edit();
    chat.message(
        1_048_577,
        json!({"@type": "messageText",
        "text": formatted(TEXT, &bold_text())}),
    );
    chat.edit();
    assert_eq!(chat.field(), TEXT);
    chat.keys("enter");
    assert_bold_kept(&chat.sent_edit());
}

/// The scheduled list is edited through the same field.
#[gpui_kit::test]
fn a_scheduled_message_keeps_its_formatting(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = Chat::text(cx, TEXT, &bold_text());
    chat.act(|app, window, cx| {
        let mut edit = app
            .session()
            .and_then(|s| s.last_editable_message(ChatId(ALICE)))
            .expect("an own message");
        let parsed = app
            .session()
            .and_then(|s| s.loaded_message(ChatId(ALICE), edit.message_id))
            .map(|m| m.content.clone())
            .expect("its content");
        edit.scheduled = true;
        let live = app.live.as_mut().expect("the live driver");
        live.driver
            .session
            .messages
            .scheduled_messages
            .rows
            .push(scheduled(edit.message_id, parsed));
        app.begin_edit(edit, window, cx);
    });
    assert_eq!(chat.field(), TEXT);
    chat.keys("enter");
    assert_bold_kept(&chat.sent_edit());
}

fn scheduled(
    id: quill::ids::MessageId,
    content: quill::telegram::envelope::MessageContent,
) -> quill::telegram::envelope::ParsedMessage {
    let raw = json!({"@type": "updateNewMessage", "message": {"@type": "message",
        "id": id.0, "chat_id": ALICE, "is_outgoing": true, "date": 0,
        "content": {"@type": "messageText", "text": formatted("x", &[])}}});
    let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> =
        std::sync::Arc::new(quill::diagnostics::MemorySink::new());
    let seq = std::sync::atomic::AtomicU64::new(0);
    let parsed =
        quill::telegram::client::copy_and_parse(&raw.to_string(), &seq, &sink).expect("parses");
    let quill::telegram::envelope::EnvelopePayload::Messages(
        quill::telegram::envelope::MessagesPayload::UpdateNewMessage(mut message),
    ) = parsed.envelope.payload
    else {
        panic!("a new message");
    };
    message.content = content;
    message
}

/// The same edit in a chat's own window.
#[gpui_kit::test]
fn an_edit_in_a_chat_window_keeps_formatting(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = Chat::text(cx, TEXT, &bold_text());
    let main: gpui_kit::AnyWindowHandle = chat.0.vcx.update(|window, _| window.window_handle());
    chat.act(|app, window, cx| app.open_chat_in_new_window(ChatId(ALICE), window, cx));
    let other = chat
        .0
        .vcx
        .cx
        .windows()
        .into_iter()
        .find(|handle| handle.window_id() != main.window_id())
        .expect("the chat window");
    let mut vcx = gpui_kit::VisualTestContext::from_window(other, &chat.0.vcx.cx);
    let app = chat.0.app.clone();
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.in_window_scope(Some(ChatId(ALICE)), cx, |app, cx| {
                let edit = app
                    .session()
                    .and_then(|s| s.last_editable_message(ChatId(ALICE)))
                    .expect("an own message");
                app.begin_edit(edit, window, cx);
            });
        });
    });
    vcx.run_until_parked();
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    assert_bold_kept(&chat.sent_edit());
}

fn confirm_open(chat: &mut Chat) -> bool {
    chat.0
        .app
        .read_with(&chat.0.vcx, |app, _| app.chat_ui.cancel_edit_confirm_open())
}

#[gpui_kit::test]
fn an_untouched_edit_cancels_without_asking(cx: &mut gpui_kit::TestAppContext) {
    let text = "a **b** bold and date";
    let entities = [
        on(text, "bold", kind("Bold")),
        on(
            text,
            "date",
            json!({"@type": "textEntityTypeDateTime",
            "unix_time": 1_800_000_000,
            "formatting_type": {"@type": "dateTimeFormattingTypeRelative"}}),
        ),
        on(text, "a", kind("ExpandableBlockQuote")),
    ];
    let mut chat = Chat::text(cx, text, &entities);
    chat.edit();
    chat.keys("escape");
    assert!(!confirm_open(&mut chat));
    assert!(
        !chat
            .0
            .app
            .read_with(&chat.0.vcx, |app, _| app.chat_ui.is_editing())
    );
}

/// Formatting alone is a change: asked about on Escape, and sent on Save.
#[gpui_kit::test]
fn a_change_of_formatting_alone_counts(cx: &mut gpui_kit::TestAppContext) {
    let bold_the_word = |chat: &mut Chat| {
        chat.act(|app, window, cx| {
            app.composer
                .update(cx, |input, cx| input.set_selected_range(2..6, cx));
            app.toggle_composer_tag(quill::composer_doc::ComposerTag::Bold, window, cx);
            // Enter is pressed with a caret, not over the selection.
            app.composer.update(cx, |input, cx| {
                let end = input.value().len();
                input.set_selected_range(end..end, cx);
            });
        });
    };
    let mut chat = Chat::text(cx, TEXT, &[]);
    chat.edit();
    bold_the_word(&mut chat);
    chat.keys("escape");
    assert!(confirm_open(&mut chat), "asked before discarding");

    let mut chat = Chat::text(cx, TEXT, &[]);
    chat.edit();
    bold_the_word(&mut chat);
    chat.keys("enter");
    assert_bold_kept(&chat.sent_edit());
}

/// A caption chosen while the media is still being sent goes out with its
/// formatting once the message has its id.
#[gpui_kit::test]
fn a_pending_medias_caption_keeps_its_formatting(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = Chat::pending(cx, media("Photo"));
    chat.edit();
    chat.keys("enter");
    assert!(
        chat.0
            .sent()
            .iter()
            .all(|r| !r["@type"].as_str().is_some_and(|t| t.starts_with("edit"))),
        "nothing is sent before the message has its id"
    );
    let mut sent = chat.message_json(2_097_152, media("Photo"));
    // The server has the caption the upload started with: none of ours.
    sent["content"]["caption"] = formatted("", &[]);
    chat.0.take(
        json!({"@type": "updateMessageSendSucceeded", "message": sent,
        "old_message_id": 1_048_576}),
    );
    assert_bold_kept(&chat.sent_edit());
}

/// The limit counts the text as it is: literal markers are text.
#[gpui_kit::test]
fn the_length_limit_counts_the_shown_text(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = Chat::text(cx, "**abcdefg**", &[]);
    chat.0.take(
        json!({"@type": "updateOption", "name": "message_text_length_max",
        "value": {"@type": "optionValueInteger", "value": "10"}}),
    );
    chat.edit();
    chat.keys("enter");
    assert!(
        chat.0
            .sent()
            .iter()
            .all(|r| r["@type"] != "editMessageText"),
        "11 characters are over 10"
    );
    assert!(
        chat.0
            .app
            .read_with(&chat.0.vcx, |app, _| app.chat_ui.is_editing())
    );
}

#[gpui_kit::test]
fn replacing_the_media_keeps_the_captions_formatting(cx: &mut gpui_kit::TestAppContext) {
    let dir = quill::scratch::unique_dir("quill-edit-format");
    std::fs::create_dir_all(&dir).expect("scratch");
    let path = dir.join("new.png");
    image::RgbImage::new(8, 8).save(&path).expect("a picture");
    let mut chat = Chat::with(cx, media("Photo"));
    chat.edit();
    let picked = path.clone();
    chat.act(move |app, _, cx| app.set_edit_replacement(&picked, cx));
    chat.keys("enter");
    let sent = chat.0.sent();
    let request = sent
        .iter()
        .find(|r| r["@type"] == "editMessageMedia")
        .expect("the replacement was sent");
    assert_bold_kept(&request["input_message_content"]["caption"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The edit bar's line stays plain text.
#[gpui_kit::test]
fn the_edit_bar_previews_plain_text(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = Chat::text(cx, "**a** bold", &[on("**a** bold", "bold", kind("Bold"))]);
    chat.edit();
    let preview = chat.0.app.read_with(&chat.0.vcx, |app, _| {
        let edit = app.chat_ui.pending_edit()?;
        app.session()?.edit_target_text(edit)
    });
    // Debug form, so the test reads the same whatever type holds the line.
    assert!(format!("{preview:?}").contains("\"**a** bold\""));
}

/// Markdown typed into an edit is applied; what the message already had
/// stays as written.
#[gpui_kit::test]
fn typed_markdown_is_applied_beside_literal_markers(cx: &mut gpui_kit::TestAppContext) {
    for (added, text, needle, entity_kind) in [
        ("**bold**", "bold", "bold", kind("Bold")),
        (
            "```\nlet a;\nlet b;\n```",
            "let a;\nlet b;",
            "let a;\nlet b;",
            kind("Pre"),
        ),
        ("> quoted", "quoted", "quoted", kind("BlockQuote")),
        (
            "[site](https://example.com)",
            "site",
            "site",
            json!({"@type": "textEntityTypeTextUrl", "url": "https://example.com"}),
        ),
    ] {
        let mut chat = Chat::text(cx, "**a**", &[]);
        chat.edit();
        let pasted = format!("**a**\n{added}");
        chat.act(move |app, window, cx| {
            app.composer
                .update(cx, |input, cx| input.set_value(pasted, window, cx));
        });
        chat.keys("enter");
        let expected = format!("**a**\n{text}");
        assert_eq!(
            canonical(&chat.sent_edit()),
            canonical(&formatted(&expected, &[on(&expected, needle, entity_kind)])),
            "{added}"
        );
    }
}

/// Saving keeps the indentation of a first line that is code.
#[gpui_kit::test]
fn leading_code_keeps_its_indentation(cx: &mut gpui_kit::TestAppContext) {
    let text = "    if x:\n        y";
    let language = json!({"@type": "textEntityTypePreCode", "language": "python"});
    for entity_kind in [kind("Code"), kind("Pre"), language] {
        round_trip(cx, text, &[on(text, text, entity_kind)]);
    }
}

/// The rich editor writes markup, which would change what an edit holds.
#[gpui_kit::test]
fn the_rich_editor_is_not_offered_during_an_edit(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = Chat::text(cx, "a\nb\nc\nd\ne", &[]);
    chat.edit();
    chat.act(|app, _, cx| assert!(app.rich_editor_entry(cx).is_none()));
    chat.act(|app, window, cx| {
        app.clear_edit(window, cx);
        app.composer
            .update(cx, |input, cx| input.set_value("a\nb\nc\nd\ne", window, cx));
        assert!(app.rich_editor_entry(cx).is_some(), "offered otherwise");
    });
}

/// What the options of the sent text edit say about the preview.
fn sent_preview(chat: &mut Chat) -> Value {
    let sent = chat.0.sent();
    let request = sent
        .iter()
        .rev()
        .find(|r| r["@type"] == "editMessageText")
        .expect("a text edit");
    request["input_message_content"]["link_preview_options"].clone()
}

/// Saving an edit keeps how the message's preview was asked for.
#[gpui_kit::test]
fn the_message_keeps_its_link_preview_choice(cx: &mut gpui_kit::TestAppContext) {
    let text = "https://a.example and https://b.example";
    let options = |is_disabled: bool, url: &str, small: bool, large: bool| {
        json!({"@type": "linkPreviewOptions", "is_disabled": is_disabled, "url": url,
            "force_small_media": small, "force_large_media": large, "show_above_text": false})
    };
    for wanted in [
        options(true, "", false, false),
        options(false, "https://b.example", false, false),
        options(false, "https://a.example", false, true),
        options(false, "", true, false),
    ] {
        let mut chat = Chat::with(
            cx,
            json!({"@type": "messageText", "text": formatted(text, &[]),
                "link_preview_options": wanted}),
        );
        chat.edit();
        chat.keys("space x enter");
        let mut sent = sent_preview(&mut chat);
        // With no link of its own, the first one is named.
        if wanted["url"] == "" && !sent["is_disabled"].as_bool().unwrap_or(true) {
            sent["url"] = json!("");
        }
        assert_eq!(sent, wanted);
    }
}

/// A secret chat has no quotes: saving sends none, and keeps the rest.
#[gpui_kit::test]
fn a_secret_chat_edit_sends_no_quote(cx: &mut gpui_kit::TestAppContext) {
    let text = "quoted bold";
    let entities = [
        on(text, "quoted", kind("BlockQuote")),
        on(text, "bold", kind("Bold")),
    ];
    let mut chat = Chat::of_type(
        cx,
        json!({"@type": "chatTypeSecret", "secret_chat_id": 7, "user_id": ALICE}),
        json!({"@type": "messageText", "text": formatted(text, &entities)}),
        json!({}),
    );
    chat.0.take(
        json!({"@type": "updateSecretChat", "secret_chat": {"@type": "secretChat",
        "id": 7, "user_id": ALICE, "state": {"@type": "secretChatStateReady"},
        "is_outbound": true, "layer": 144}}),
    );
    chat.edit();
    chat.keys("space x enter");
    assert_eq!(
        canonical(&chat.sent_edit()),
        canonical(&formatted(
            "quoted bold x",
            &[on(text, "bold", kind("Bold"))]
        ))
    );
}

#[gpui_kit::test]
fn an_edit_in_a_forum_topic_keeps_its_formatting(cx: &mut gpui_kit::TestAppContext) {
    use crate::ui::topic_jump_tests::{FORUM, TALK};
    let text = "bold word";
    let entities = [on(text, "bold", kind("Bold"))];
    let mut chat = Chat(Forum::new(cx));
    chat.0.open_forum();
    chat.0.open_topic(TALK);
    chat.0.take(
        json!({"@type": "updateNewMessage", "message": {"@type": "message",
        "id": 5_000, "chat_id": FORUM.0, "is_outgoing": true, "date": 1_795_000_000,
        "sender_id": {"@type": "messageSenderUser", "user_id": 1},
        "topic_id": {"@type": "messageTopicForum", "forum_topic_id": TALK},
        "content": {"@type": "messageText", "text": formatted(text, &entities)}}}),
    );
    chat.act(|app, window, cx| {
        let edit = app
            .session()
            .and_then(|s| s.last_editable_message(FORUM))
            .expect("an own message in the topic");
        app.begin_edit(edit, window, cx);
    });
    chat.keys("space x enter");
    assert_eq!(
        canonical(&chat.sent_edit()),
        canonical(&formatted("bold word x", &entities))
    );
}

/// A new cover resends the video with the caption as it was.
#[gpui_kit::test]
fn a_new_cover_keeps_the_caption_formatting(cx: &mut gpui_kit::TestAppContext) {
    let text = "bold caption";
    let entities = [on(text, "bold", kind("Bold"))];
    let video = json!({"@type": "messageVideo", "caption": formatted(text, &entities),
        "video": {"@type": "video", "duration": 3, "width": 320, "height": 240,
            "video": {"@type": "file", "id": 902, "size": 100,
                "local": {"@type": "localFile", "path": "", "is_downloading_completed": false},
                "remote": {"@type": "remoteFile", "id": "r", "unique_id": "u"}}}});
    let mut chat = Chat::with(cx, video);
    // Covers are offered in channels, Saved Messages and chats with bots.
    chat.0.take(
        json!({"@type": "updateUser", "user": {"@type": "user", "id": ALICE,
        "first_name": "Alice", "last_name": "", "type": {"@type": "userTypeBot"}}}),
    );
    chat.edit();
    let dir = quill::scratch::unique_dir("quill-edit-cover");
    let cover = dir.join("cover.png");
    image::RgbImage::new(32, 24)
        .save(&cover)
        .expect("a cover file");
    chat.act(move |app, _, _| {
        if let Some(edit) = app.chat_ui.pending_edit_mut() {
            edit.media_edit.cover = Some(cover);
        }
    });
    chat.keys("enter");
    let sent = chat.0.sent();
    let request = sent
        .iter()
        .find(|r| r["@type"] == "editMessageMedia")
        .expect("the video is resent");
    assert!(!request["input_message_content"]["video"]["cover"].is_null());
    assert_eq!(
        canonical(&request["input_message_content"]["caption"]),
        canonical(&formatted(text, &entities))
    );
}

/// A word changed on both sides, key by key: its markers stay text.
#[gpui_kit::test]
fn changing_around_literal_markers_keeps_them(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = Chat::text(cx, "(**note**)", &[]);
    chat.edit();
    chat.keys("backspace ] home delete [ end enter");
    assert_eq!(chat.sent_edit()["text"], "[**note**]");
    assert_eq!(chat.sent_edit()["entities"], json!([]));
}

/// An edit started while the rich editor writes a new message keeps its own
/// formatting, and the rich draft is there again afterwards.
#[gpui_kit::test]
fn editing_over_the_rich_editor_keeps_both(cx: &mut gpui_kit::TestAppContext) {
    let text = "folded words";
    let entities = [on(text, text, kind("ExpandableBlockQuote"))];
    let mut chat = Chat::text(cx, text, &entities);
    chat.act(|app, window, cx| {
        app.chat_ui.rich.set_editor(true);
        app.set_composer_markup("# Title\nbody", window, cx);
    });
    chat.edit();
    chat.keys("space x enter");
    assert_eq!(
        canonical(&chat.sent_edit()),
        canonical(&formatted("folded words x", &entities))
    );
    chat.act(|app, window, cx| {
        app.clear_edit(window, cx);
        let rich = app.stored_rich_draft().map(|rich| rich.markup());
        assert!(rich.is_some_and(|markup| markup.contains("Title")));
    });
}

/// The counter counts what Save will send: typed markers are not in it.
#[gpui_kit::test]
fn the_length_counter_leaves_typed_markers_out(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = Chat::text(cx, "abc", &[]);
    chat.0.take(
        json!({"@type": "updateOption", "name": "message_text_length_max",
        "value": {"@type": "optionValueInteger", "value": "6"}}),
    );
    chat.edit();
    chat.act(|app, window, cx| {
        app.composer
            .update(cx, |input, cx| input.set_value("abc **d**", window, cx));
        assert!(app.text_limit_bar(cx).is_none(), "\"abc d\" fits");
        app.composer
            .update(cx, |input, cx| input.set_value("abc defg", window, cx));
        assert!(app.text_limit_bar(cx).is_some());
    });
}
