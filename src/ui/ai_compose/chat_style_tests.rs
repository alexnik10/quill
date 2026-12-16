//! GPUI UI tests for TDLib 1.8.71/72 per-chat AI text composition parameters
//! ("Always use in this chat"), Find Style (`searchTextCompositionStyle`),
//! send-time auto-rewrite, composer option chip, Send menu actions, and
//! voice/video transcript AI cleanup (`fixRecognizedTextWithAi`).
use super::chat_style::parse_style_query;
use super::tests::{frames, open_main};
use crate::ui::ai_compose::AutoRewriteStage;
use crate::ui::ai_compose_state::{AiComposeView, PreviewStage};
use crate::ui::app::QuillApp;
use crate::ui::shell::DialogKind;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, VisualTestContext};
use quill::ai_compose::{AiBoxError, AiComposeMode, AiResult, TextCompositionParameters};
use quill::ids::{ChatId, MessageId, RequestId};
use quill::state::{TranscriptFixStage, TranscriptView};
use serde_json::json;

fn shown(vcx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    frames(vcx);
    let id = id.into();
    vcx.update(move |window, _| window.try_find(id).is_some())
}

fn has_bounds(vcx: &mut VisualTestContext, id: &'static str) -> bool {
    frames(vcx);
    vcx.debug_bounds(id).is_some()
}

fn click_control(vcx: &mut VisualTestContext, id: &'static str) {
    frames(vcx);
    vcx.update(|window, cx| window.click(id, cx));
    frames(vcx);
}

fn close_ai(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update_in(vcx, |app, window, cx| {
        app.close_ai_compose(cx);
        app.close_kit_dialog_if_done(DialogKind::AiCompose, window, cx);
    });
    frames(vcx);
}

fn inject_json(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, value: serde_json::Value) {
    let raw = value.to_string();
    app.update(vcx, |app, cx| {
        let last = app.demo_session.as_ref().map_or(0, |s| s.last_seq);
        app.demo_ui
            .seq
            .fetch_max(last, std::sync::atomic::Ordering::Relaxed);
        let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> = app.demo_ui.sink.clone();
        let owned = quill::telegram::client::copy_and_parse(&raw, &app.demo_ui.seq, &sink)
            .expect("valid test TDLib update");
        if let Some(session) = app.demo_session.as_mut() {
            session.apply(owned);
        }
        cx.notify();
    });
    frames(vcx);
}

#[test]
fn parse_style_query_parses_slugs_and_links() {
    assert_eq!(parse_style_query("pirate").as_deref(), Some("pirate"));
    assert_eq!(
        parse_style_query("  https://t.me/addstyle/pirate?single  ").as_deref(),
        Some("pirate")
    );
    assert_eq!(
        parse_style_query("tg://addstyle?slug=pirate#top").as_deref(),
        Some("pirate")
    );
    assert_eq!(parse_style_query(""), None);
    assert_eq!(parse_style_query("two words"), None);
    assert_eq!(parse_style_query("bad/path"), None);
}

#[gpui_kit::test]
fn always_use_in_chat_switch_requires_premium_prefills_and_turns_off_without_premium(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (app, mut main) = open_main(cx);
    let chat_id = app.read_with(&main, |app, _| app.open_chat_id().expect("open chat"));

    assert!(shown(&mut main, "ai-chat-style-switch"));

    // Turning ON without Premium opens the Premium hub instead of saving.
    app.update(&mut main, |app, _| {
        if let Some(s) = app.demo_session.as_mut() {
            s.payments.premium_option = Some(false);
        }
    });
    click_control(&mut main, "ai-chat-style-switch");
    assert!(app.read_with(&main, |app, _| {
        app.session().is_some_and(|s| s.payments.hub.premium_open())
    }));

    // Close Premium, turn Premium ON, reopen AI Compose on Translate, and save chat style.
    app.update_in(&mut main, |app, window, cx| {
        app.close_premium(cx);
        app.close_kit_dialog_if_done(DialogKind::PremiumFeatures, window, cx);
        if let Some(s) = app.demo_session.as_mut() {
            s.payments.premium_option = Some(true);
        }
        app.open_ai_compose(window, cx);
        app.ai_compose_update(window, cx, |ai| ai.set_mode(AiComposeMode::Translate));
    });
    frames(&mut main);
    click_control(&mut main, "ai-chat-style-switch");
    let saved = app.read_with(&main, |app, _| {
        app.session().and_then(|s| {
            s.messages
                .ai_compose
                .chat_text_composition_parameters(chat_id)
                .cloned()
        })
    });
    assert!(
        saved.is_some(),
        "switch saved chat textCompositionParameters"
    );

    // Re-opening AI Compose pre-populates from saved per-chat parameters.
    close_ai(&app, &mut main);
    app.update_in(&mut main, |app, window, cx| {
        app.open_ai_compose(window, cx);
        let open = app.ai_compose.open.as_ref().expect("ai compose reopened");
        assert_eq!(open.ai.mode(), AiComposeMode::Translate);
        assert_eq!(
            open.ai.translate_to(),
            saved.as_ref().expect("saved").translate_to_language_code
        );
    });

    // Turning an already-active style OFF works even if Premium is off.
    app.update(&mut main, |app, _| {
        if let Some(s) = app.demo_session.as_mut() {
            s.payments.premium_option = Some(false);
        }
    });
    click_control(&mut main, "ai-chat-style-switch");
    let cleared = app.read_with(&main, |app, _| {
        (
            app.session().and_then(|s| {
                s.messages
                    .ai_compose
                    .chat_text_composition_parameters(chat_id)
                    .cloned()
            }),
            app.session().is_some_and(|s| s.payments.hub.premium_open()),
        )
    });
    assert_eq!(cleared, (None, false));
}

#[gpui_kit::test]
fn composer_chip_send_menu_and_auto_rewrite_lifecycle(cx: &mut gpui_kit::TestAppContext) {
    let (app, mut main) = open_main(cx);
    close_ai(&app, &mut main);
    let chat_id = app.read_with(&main, |app, _| app.open_chat_id().expect("open chat"));

    app.update(&mut main, |app, cx| {
        let params = TextCompositionParameters {
            translate_to_language_code: String::new(),
            style_name: "formal".into(),
            add_emojis: false,
            fix_text: false,
        };
        if let Some(s) = app.demo_session.as_mut() {
            s.payments.premium_option = Some(true);
            s.messages
                .ai_compose
                .apply_chat_params_update(chat_id.0, Some(params));
        }
        cx.notify();
    });
    assert!(has_bounds(&mut main, "chip-ai-style"));
    assert!(shown(&mut main, "chip-ai-style-clear"));
    let menu_state = app.read_with(&main, |app, _| app.send_options_state());
    assert!(menu_state.has_ai_chat_style);
    assert!(menu_state.ai_compose_available);

    // Submitting enters AutoRewriteStage::Rewriting; editing draft mid-flight aborts stale send.
    let first_req = app.update_in(&mut main, |app, window, cx| {
        app.set_composer_markup("hello team", window, cx);
        app.submit_from_send_button(Default::default(), window, cx);
        match &app.chat_ui.ai_auto_rewrite {
            AutoRewriteStage::Rewriting { request, .. } => *request,
            other => panic!("expected Rewriting, got {other:?}"),
        }
    });
    app.update_in(&mut main, |app, window, cx| {
        app.set_composer_markup("changed draft", window, cx);
        if let Some(s) = app.demo_session.as_mut() {
            s.messages.ai_compose.auto_rewrite_answers.push(
                first_req,
                Ok(AiResult {
                    text: "Stale rewrite".into(),
                    entities: Vec::new(),
                    diff: None,
                }),
            );
        }
        cx.notify();
    });
    frames(&mut main);
    let after_edit = app.read_with(&main, |app, cx| {
        (app.chat_ui.ai_auto_rewrite.clone(), app.composer_markup(cx))
    });
    assert_eq!(after_edit, (AutoRewriteStage::Idle, "changed draft".into()));

    // FloodPremium error settles back to Idle and preserves draft untouched.
    let flood_req = app.update_in(&mut main, |app, window, cx| {
        app.set_composer_markup("keep this draft", window, cx);
        app.submit_from_send_button(Default::default(), window, cx);
        match &app.chat_ui.ai_auto_rewrite {
            AutoRewriteStage::Rewriting { request, .. } => *request,
            other => panic!("expected Rewriting, got {other:?}"),
        }
    });
    app.update(&mut main, |app, cx| {
        if let Some(s) = app.demo_session.as_mut() {
            s.messages
                .ai_compose
                .auto_rewrite_answers
                .push(flood_req, Err(AiBoxError::FloodPremium));
        }
        cx.notify();
    });
    frames(&mut main);
    assert_eq!(
        app.read_with(&main, |app, _| app.chat_ui.ai_auto_rewrite.clone()),
        AutoRewriteStage::Idle
    );
    assert_eq!(
        app.read_with(&main, |app, cx| app.composer_markup(cx)),
        "keep this draft"
    );

    // Clicking clear button on the composer chip resets chat style parameters.
    click_control(&mut main, "chip-ai-style-clear");
    assert!(!has_bounds(&mut main, "chip-ai-style"));
    assert_eq!(
        app.read_with(&main, |app, _| app.session().and_then(|s| s
            .messages
            .ai_compose
            .chat_text_composition_parameters(chat_id)
            .cloned())),
        None
    );
}

#[gpui_kit::test]
fn find_style_typing_enables_search_button_and_submits(cx: &mut gpui_kit::TestAppContext) {
    let (app, mut main) = open_main(cx);

    // Open Find Style with an empty field: Search starts disabled.
    app.update_in(&mut main, |app, window, cx| {
        app.ai_compose
            .style_search
            .update(cx, |input, cx| input.set_value("", window, cx));
        app.set_ai_compose_view(AiComposeView::FindStyle, cx);
        app.ai_compose
            .style_search
            .update(cx, |input, cx| input.focus(window, cx));
    });
    frames(&mut main);
    let initially_disabled = main.update(|window, _| {
        window
            .try_find("ai-style-find-submit")
            .expect("find submit")
            .disabled()
    });
    assert_eq!(initially_disabled, Some(true));

    // Typing without a manual QuillApp::cx.notify() relies on style_search's
    // InputEvent::Change subscription to re-render and enable Search.
    main.simulate_keystrokes("pirate");
    frames(&mut main);
    let enabled_after_typing = main.update(|window, _| {
        window
            .try_find("ai-style-find-submit")
            .expect("find submit")
            .disabled()
    });
    assert_ne!(
        enabled_after_typing,
        Some(true),
        "typing into style_search must enable Find Style Search"
    );

    click_control(&mut main, "ai-style-find-submit");
    let preview = app.read_with(&main, |app, _| {
        (
            app.ai_compose.open.is_none(),
            app.ai_compose.preview.as_ref().map(|p| {
                (
                    p.name.clone(),
                    matches!(p.stage, PreviewStage::LookingUp { .. }),
                )
            }),
        )
    });
    assert_eq!(preview, (true, Some(("pirate".into(), true))));
}

#[gpui_kit::test]
fn find_style_view_and_secret_chat_guards(cx: &mut gpui_kit::TestAppContext) {
    let (app, mut main) = open_main(cx);
    let normal_chat = app.read_with(&main, |app, _| app.open_chat_id().expect("normal chat"));

    // FindStyle sub-view renders input and submit button.
    app.update(&mut main, |app, cx| {
        app.set_ai_compose_view(AiComposeView::FindStyle, cx);
    });
    assert!(shown(&mut main, "ai-style-find-submit"));
    close_ai(&app, &mut main);

    // Secret chat blocks AI compose dialog and send-menu AI options.
    inject_json(
        &app,
        &mut main,
        json!({
            "@type": "updateNewChat",
            "chat": {
                "id": 31,
                "title": "Secret",
                "type": {"@type": "chatTypeSecret", "secret_chat_id": 31, "user_id": 7},
                "unread_count": 0
            }
        }),
    );
    app.update_in(&mut main, |app, window, cx| {
        app.select_listed_chat(ChatId(31), window, cx);
        app.open_ai_compose(window, cx);
        assert!(
            app.ai_compose.open.is_none(),
            "secret chat blocks AI compose"
        );
        let state = app.send_options_state();
        assert!(!state.has_ai_chat_style);
        assert!(!state.ai_compose_available);
        app.select_listed_chat(normal_chat, window, cx);
    });
}

#[gpui_kit::test]
fn voice_transcript_ai_cleanup_renders_toggles_handles_flood_and_hides_in_secret(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (app, mut main) = open_main(cx);
    close_ai(&app, &mut main);
    let chat_id = app.read_with(&main, |app, _| app.open_chat_id().expect("open chat"));

    for (id, text) in [
        (9001i64, "uh hey team tomorrow works"),
        (9002i64, "second raw voice note"),
    ] {
        inject_json(
            &app,
            &mut main,
            json!({
                "@type": "updateNewMessage",
                "message": {
                    "id": id,
                    "chat_id": chat_id.0,
                    "is_outgoing": false,
                    "date": 1_799_000_000 + id,
                    "content": {
                        "@type": "messageVoiceNote",
                        "voice_note": {
                            "@type": "voiceNote",
                            "duration": 8,
                            "waveform": "",
                            "mime_type": "audio/ogg",
                            "speech_recognition_result": {
                                "@type": "speechRecognitionResultText",
                                "text": text
                            },
                            "voice": {
                                "@type": "file",
                                "id": id,
                                "size": 100,
                                "expected_size": 100,
                                "local": {"@type": "localFile", "path": "", "can_be_downloaded": true, "can_be_deleted": false, "is_downloading_active": false, "is_downloading_completed": false, "download_offset": 0, "downloaded_prefix_size": 0, "downloaded_size": 0},
                                "remote": {"@type": "remoteFile", "id": "R", "unique_id": "u", "is_uploading_active": false, "is_uploading_completed": true, "uploaded_size": 100}
                            }
                        },
                        "caption": {"@type": "formattedText", "text": "", "entities": []},
                        "is_listened": false
                    }
                }
            }),
        );
    }

    assert!(
        has_bounds(&mut main, "transcript-ai-fix-9001"),
        "voice transcript cleanup link should render in normal chat"
    );

    // Cleaned state toggles Cleaned <-> Original; FloodPremium keeps original + Premium link.
    app.update(&mut main, |app, cx| {
        let s = app.demo_session.as_mut().unwrap();
        s.messages.ai_compose.begin_transcript_fix(
            chat_id,
            MessageId(9001),
            RequestId(1),
            "uh hey team tomorrow works".into(),
        );
        s.messages.ai_compose.finish_transcript_fix(
            chat_id,
            MessageId(9001),
            RequestId(1),
            "Hey team, tomorrow works.".into(),
            Vec::new(),
        );
        s.messages.ai_compose.begin_transcript_fix(
            chat_id,
            MessageId(9002),
            RequestId(2),
            "second raw voice note".into(),
        );
        s.messages.ai_compose.fail_transcript_fix(
            chat_id,
            MessageId(9002),
            RequestId(2),
            AiBoxError::FloodPremium,
        );
        cx.notify();
    });
    frames(&mut main);

    assert!(
        has_bounds(&mut main, "transcript-ai-toggle-9001"),
        "cleaned transcript toggle should render"
    );
    assert!(
        has_bounds(&mut main, "transcript-ai-premium-9002"),
        "FloodPremium notice should render"
    );

    app.update(&mut main, |app, cx| {
        app.toggle_transcript_ai_view(chat_id, MessageId(9001), cx);
    });
    assert!(matches!(
        app.read_with(&main, |app, _| app
            .session()
            .unwrap()
            .messages
            .ai_compose
            .transcript_fix(chat_id, MessageId(9001))
            .cloned()),
        Some(TranscriptFixStage::Fixed {
            view: TranscriptView::Original,
            ..
        })
    ));

    // Secret chat voice note must never show AI transcript cleanup.
    inject_json(
        &app,
        &mut main,
        json!({
            "@type": "updateNewChat",
            "chat": {
                "id": 31,
                "title": "Secret",
                "type": {"@type": "chatTypeSecret", "secret_chat_id": 31, "user_id": 7},
                "unread_count": 0
            }
        }),
    );
    inject_json(
        &app,
        &mut main,
        json!({
            "@type": "updateNewMessage",
            "message": {
                "id": 9003,
                "chat_id": 31,
                "is_outgoing": false,
                "date": 1_799_000_003,
                "content": {
                    "@type": "messageVoiceNote",
                    "voice_note": {
                        "@type": "voiceNote",
                        "duration": 5,
                        "waveform": "",
                        "mime_type": "audio/ogg",
                        "speech_recognition_result": {"@type": "speechRecognitionResultText", "text": "secret transcript"},
                        "voice": {
                            "@type": "file",
                            "id": 9003,
                            "size": 100,
                            "expected_size": 100,
                            "local": {"@type": "localFile", "path": "", "can_be_downloaded": true, "can_be_deleted": false, "is_downloading_active": false, "is_downloading_completed": false, "download_offset": 0, "downloaded_prefix_size": 0, "downloaded_size": 0},
                            "remote": {"@type": "remoteFile", "id": "R3", "unique_id": "u3", "is_uploading_active": false, "is_uploading_completed": true, "uploaded_size": 100}
                        }
                    },
                    "caption": {"@type": "formattedText", "text": "", "entities": []},
                    "is_listened": false
                }
            }
        }),
    );
    app.update_in(&mut main, |app, window, cx| {
        app.select_listed_chat(ChatId(31), window, cx);
    });
    frames(&mut main);
    assert!(
        !has_bounds(&mut main, "transcript-ai-fix-9003"),
        "secret chat must hide AI transcript cleanup"
    );
}
