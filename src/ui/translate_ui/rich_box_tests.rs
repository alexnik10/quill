//! GPUI UI tests for rich message & rich draft translation (`translateRichMessage`,
//! `translateMessageRichMessage`, tone pills, whole-chat in-place replacement).
use super::TranslateSource;
use super::dialog_state::{TranslateAsk, TranslateStage};
use crate::ui::app::QuillApp;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, px, size};
use quill::ids::{ChatId, MessageId};
use quill::state::Translation;
use quill::telegram::envelope::RichMessageContent;
use quill::translate::TranslationTone;
use serde_json::json;

const CHANNEL: ChatId = ChatId(13);

fn frames(vcx: &mut VisualTestContext) {
    vcx.update(|window, cx| {
        for _ in 0..2 {
            window.render_frame(cx);
        }
    });
    vcx.run_until_parked();
}

fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-chat-translate");
    let handle = cx.open_window(size(px(1100.), px(800.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        let shell = cx.new(|_| QuillShell::new(view.clone()));
        *slot_in.borrow_mut() = Some(view);
        Root::new(shell, window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    frames(&mut vcx);
    let app = slot.borrow().clone().expect("the window opened");
    app.update(&mut vcx, |app, _| {
        // Keep test prefs isolated in memory so parallel UI tests sharing the
        // disk prefs directory cannot flip show_button/translate_chats/hidden.
        let prefs = &mut app.preferences.translate.prefs;
        prefs.show_button = true;
        prefs.translate_chats = true;
        prefs.translate_to.clear();
        prefs.skip_languages.clear();
        prefs.set_bar_hidden(&quill::ids::AccountKey::primary(), CHANNEL.0, false);
    });
    (app, vcx)
}

fn shown(vcx: &mut VisualTestContext, id: &'static str) -> bool {
    frames(vcx);
    vcx.update(|window, _| window.try_find(id).is_some())
}

fn click(vcx: &mut VisualTestContext, id: &'static str) {
    frames(vcx);
    vcx.update(|window, cx| window.click(id, cx));
    frames(vcx);
}

fn rich_content(text: &str) -> RichMessageContent {
    let val = json!({
        "@type": "richMessage",
        "blocks": [{"@type": "pageBlockParagraph", "text": {"@type": "richTextPlain", "text": text}}],
        "is_full": true
    });
    let (blocks, is_full) = quill::rich::parse_rich_message(&val);
    RichMessageContent {
        blocks,
        is_full,
        quote_texts: Default::default(),
    }
}

fn inject_rich_post(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, id: i64, text: &str) {
    let raw = json!({
        "@type": "updateNewMessage",
        "message": {
            "id": id,
            "chat_id": CHANNEL.0,
            "is_outgoing": false,
            "is_channel_post": true,
            "date": 1799000000 + id,
            "content": {
                "@type": "messageRichMessage",
                "message": {
                    "@type": "richMessage",
                    "blocks": [{"@type": "pageBlockParagraph", "text": {"@type": "richTextPlain", "text": text}}],
                    "is_full": true
                }
            }
        }
    })
    .to_string();
    app.update(vcx, |app, cx| {
        let last = app.demo_session.as_ref().map_or(0, |s| s.last_seq);
        app.demo_ui
            .seq
            .fetch_max(last, std::sync::atomic::Ordering::Relaxed);
        let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> = app.demo_ui.sink.clone();
        let owned = quill::telegram::client::copy_and_parse(&raw, &app.demo_ui.seq, &sink)
            .expect("valid rich message");
        if let Some(session) = app.demo_session.as_mut() {
            session.apply(owned);
        }
        cx.notify();
    });
    frames(vcx);
}

#[gpui_kit::test]
fn rich_message_translate_eligibility_and_dialog_tones(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    inject_rich_post(&app, &mut vcx, 299, "Hola amigos bienvenidos");

    let eligible = app.read_with(&vcx, |app, _| {
        let msg = app
            .session()
            .and_then(|s| s.histories.get(&CHANNEL.0))
            .and_then(|h| h.messages.get(&299))
            .expect("rich post");
        app.message_can_translate(CHANNEL, msg)
    });
    assert!(eligible);

    app.update_in(&mut vcx, |app, window, cx| {
        app.open_translate_message(CHANNEL, MessageId(299), window, cx);
        let to = app.translate.dialog.as_ref().expect("dialog open").to;
        let req = app.demo_session.as_mut().unwrap().begin_translation(
            quill::state::TranslateTarget::RichMessage {
                chat_id: CHANNEL.0,
                message_id: 299,
                tone: TranslationTone::Neutral,
            },
            to,
            Some(CHANNEL),
        );
        app.demo_session.as_mut().unwrap().finish_translation(
            req,
            Translation::DoneRich(rich_content("Hello friends welcome")),
        );
        cx.notify();
    });

    assert!(shown(&mut vcx, "translate-tone-neutral"));
    assert!(shown(&mut vcx, "translate-tone-formal"));
    assert!(shown(&mut vcx, "translate-tone-casual"));
    frames(&mut vcx);
    assert!(vcx.debug_bounds("translate-result").is_some());
    assert!(shown(&mut vcx, "translate-copy"));

    click(&mut vcx, "translate-tone-formal");
    let tone = app.read_with(&vcx, |app, _| {
        app.translate
            .dialog
            .as_ref()
            .and_then(|d| d.current_box())
            .map(|b| b.tone)
    });
    assert_eq!(tone, Some(TranslationTone::Formal));
}

#[gpui_kit::test]
fn whole_chat_translation_replaces_rich_message_in_place(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    inject_rich_post(&app, &mut vcx, 300, "Buenos dias equipo");

    app.update(&mut vcx, |app, cx| {
        app.toggle_chat_translation(CHANNEL, cx);
        let to = app
            .session()
            .and_then(|s| s.chat_translated_to(CHANNEL))
            .expect("chat translation enabled")
            .to_string();
        let req = app.demo_session.as_mut().unwrap().begin_translation(
            quill::state::TranslateTarget::RichMessage {
                chat_id: CHANNEL.0,
                message_id: 300,
                tone: TranslationTone::Neutral,
            },
            &to,
            Some(CHANNEL),
        );
        app.demo_session.as_mut().unwrap().finish_translation(
            req,
            Translation::DoneRich(rich_content("Good morning team")),
        );

        let msg = app
            .session()
            .unwrap()
            .histories
            .get(&CHANNEL.0)
            .unwrap()
            .messages
            .get(&300)
            .unwrap()
            .clone();
        assert!(
            !app.message_can_translate(CHANNEL, &msg),
            "already-translated rich post hides duplicate Translate item"
        );
        let mut msgs = vec![msg];
        app.apply_chat_translation(CHANNEL, &mut msgs);
        assert_eq!(msgs[0].content.preview(), "Good morning team");
    });
}

#[gpui_kit::test]
fn rich_draft_translate_opens_and_applies_to_composer(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.chat_ui.rich.set_editor(true);
        app.set_composer_markup("# Titulo\nHola amigos", window, cx);
        app.open_translate_rich_draft(window, cx);
        let job = app.demo_session.as_mut().unwrap().begin_translation(
            quill::state::TranslateTarget::RichDraft,
            "en",
            Some(CHANNEL),
        );
        app.demo_session.as_mut().unwrap().finish_translation(
            job,
            Translation::DoneRich(rich_content("Title\nHello friends")),
        );
        if let Some(dialog) = app.translate.dialog.as_mut()
            && let TranslateStage::Box(shown) = &mut dialog.stage
        {
            assert!(matches!(shown.source, TranslateSource::RichDraft { .. }));
            shown.ask = TranslateAsk::Job(job);
        }
        cx.notify();
    });
    assert!(shown(&mut vcx, "translate-apply-rich"));
    click(&mut vcx, "translate-apply-rich");
    let (closed, updated) = app.read_with(&vcx, |app, cx| {
        (app.translate.dialog.is_none(), app.composer_markup(cx))
    });
    assert!(closed);
    assert!(updated.contains("Hello friends"), "updated={updated}");
}

#[gpui_kit::test]
fn rich_draft_translate_apply_skips_when_open_chat_changed(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let other_chat = app.read_with(&vcx, |app, _| {
        let s = app.session().expect("session");
        s.histories
            .keys()
            .copied()
            .find(|&id| id != CHANNEL.0)
            .map(ChatId)
            .expect("another demo chat")
    });
    app.update_in(&mut vcx, |app, window, cx| {
        app.chat_ui.rich.set_editor(true);
        app.set_composer_markup("# Titulo\nHola amigos", window, cx);
        app.open_translate_rich_draft(window, cx);
        let job = app.demo_session.as_mut().unwrap().begin_translation(
            quill::state::TranslateTarget::RichDraft,
            "en",
            Some(CHANNEL),
        );
        app.demo_session.as_mut().unwrap().finish_translation(
            job,
            Translation::DoneRich(rich_content("Title\nTranslated from channel")),
        );
        if let Some(dialog) = app.translate.dialog.as_mut()
            && let TranslateStage::Box(shown) = &mut dialog.stage
        {
            shown.ask = TranslateAsk::Job(job);
        }
        app.select_listed_chat(other_chat, window, cx);
        app.chat_ui.rich.set_editor(true);
        app.set_composer_markup("keep other chat draft", window, cx);
        app.apply_translated_rich_draft(
            CHANNEL,
            &rich_content("Title\nTranslated from channel"),
            window,
            cx,
        );
    });
    frames(&mut vcx);
    let (closed, draft_in_other) = app.read_with(&vcx, |app, cx| {
        (app.translate.dialog.is_none(), app.composer_markup(cx))
    });
    assert!(closed);
    assert_eq!(draft_in_other, "keep other chat draft");
}
