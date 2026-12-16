//! `ready-ai-compose`: the AI compose box over a three-line draft in the
//! open chat, with four styles (one with a resolved custom emoji, one
//! with a creator). `QUILL_DEMO_AI` picks what shows: `translate` (the
//! default: "To English" with a result), `style` (a picked style with its
//! author line), `fix` (a diff with inserted, replaced and deleted text),
//! `loading` (Fix waiting on its answer), `waiting` (the Style tab with
//! nothing picked), `flood` (the daily limit: Increase Limit),
//! `languages` (the language picker), `about` (About AI Editor),
//! `button` (the box closed, the composer's AI button and its hint), or
//! one of the style variants in `style_demo`.

use super::session_mut;
use crate::ui::ai_compose_state::AiComposeView;
use crate::ui::app::QuillApp;
use crate::ui::screenshot_demo::{DemoSpec, register_demos};
use gpui_kit::*;
use quill::ai_compose::{
    AiBoxError, AiComposeMode, AiResult, CardState, DiffEntity, DiffKind, DiffText,
    TextCompositionStyle, prefs,
};
use quill::diagnostics::{DiagnosticSink, MemorySink};
use quill::state::Session;
use quill::text::{TextEntity, TextEntityKind};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

register_demos![
    DemoSpec::ready(
        "ready-ai-compose",
        crate::ui::demo::seed_ready_custom_emoji_session,
        "screenshot demo — the AI compose box over a three-line draft"
    )
    .setup(QuillApp::demo_ai_compose),
];

pub(super) const CREATOR: i64 = 21;

pub(super) const DRAFT: &str =
    "Hi team,\nthe launch moves to Thursday afternoon.\nLet me know if anything blocks the review.";
const SPANISH_DRAFT: &str = "Hola equipo,\nel lanzamiento pasa al jueves por la tarde.\nAvísenme si algo bloquea la revisión.";
const TYPO_DRAFT: &str =
    "Hi team,\nthe lanch moves to thursday afternon.\nLet me know if anythig really blocks review.";

fn style(
    name: &str,
    title: &str,
    custom_emoji_id: i64,
    creator_user_id: i64,
) -> TextCompositionStyle {
    TextCompositionStyle {
        name: name.into(),
        custom_emoji_id,
        title: title.into(),
        is_custom: creator_user_id != 0,
        is_creator: false,
        install_count: 0,
        prompt: String::new(),
        creator_user_id,
        english_example: None,
    }
}

pub(super) fn seed_ai_compose(session: &mut Session, seq: &AtomicU64, sink: &Arc<MemorySink>) {
    let sink: Arc<dyn DiagnosticSink> = sink.clone();
    let user = format!(
        r#"{{"@type":"updateUser","user":{{"id":{CREATOR},"first_name":"Maya","last_name":"Chen","accent_color_id":2,"type":{{"@type":"userTypeRegular"}}}}}}"#
    );
    if let Some(owned) = quill::telegram::client::copy_and_parse(&user, seq, &sink) {
        session.apply(owned);
    }
    let ai = &mut session.messages.ai_compose;
    ai.styles.set_server(vec![
        style("formal", "Formal", 0, 0),
        style("friendly", "Friendly", 4242, 0),
        style("pirate", "Pirate", 0, CREATOR),
        style("poem", "Poem", 0, 0),
    ]);
}

fn text_result(text: &str, bold: Option<&str>) -> AiResult {
    let entities = bold
        .and_then(|word| text.find(word).map(|start| (start, start + word.len())))
        .map(|(utf8_start, utf8_end)| TextEntity {
            utf8_start,
            utf8_end,
            kind: TextEntityKind::Bold,
        })
        .into_iter()
        .collect();
    AiResult {
        text: text.into(),
        entities,
        diff: None,
    }
}

fn edit(text: &str, needle: &str, kind: DiffKind) -> DiffEntity {
    let offset = text.find(needle).unwrap_or(0);
    DiffEntity {
        offset: i32::try_from(offset).unwrap_or(0),
        length: i32::try_from(needle.len()).unwrap_or(0),
        kind,
    }
}

pub(super) fn fix_result() -> AiResult {
    let shown = "Hi team,\nthe launch moves to Thursday afternoon.\nPlease let me know if anything really blocks the review.";
    let replace = |old: &str| DiffKind::Replace {
        old_text: old.into(),
    };
    AiResult {
        text: "Hi team,\nthe launch moves to Thursday afternoon.\nPlease let me know if anything blocks the review.".into(),
        entities: Vec::new(),
        diff: Some(DiffText {
            text: shown.into(),
            edits: vec![
                edit(shown, "launch", replace("lanch")),
                edit(shown, "Thursday", replace("thursday")),
                edit(shown, "afternoon", replace("afternon")),
                edit(shown, "Please let", replace("Let")),
                edit(shown, "anything", replace("anythig")),
                edit(shown, "really ", DiffKind::Delete),
                DiffEntity {
                    length: 4,
                    ..edit(shown, "the review", DiffKind::Insert)
                },
            ],
        }),
    }
}

impl QuillApp {
    pub(super) fn demo_ai_answer(&mut self, outcome: Result<AiResult, AiBoxError>) {
        let request = match self.ai_compose.open.as_ref().map(|open| open.ai.card()) {
            Some(CardState::Loading { request }) => *request,
            _ => return,
        };
        if let Some(session) = session_mut(self) {
            session
                .messages
                .ai_compose
                .box_answers
                .push(request, outcome);
        }
    }

    fn apply_ai_demo_appearance(&mut self, cx: &mut Context<Self>) {
        let theme_override = match std::env::var("QUILL_DEMO_THEME").as_deref() {
            Ok("light") => Some(quill::settings::ThemeChoice::Light),
            Ok("dark") => Some(quill::settings::ThemeChoice::Dark),
            _ => None,
        };
        let glass_on =
            std::env::var("QUILL_DEMO_GLASSINESS").is_ok_and(|v| !v.is_empty() && v != "off");
        let compact = std::env::var("QUILL_DEMO_DENSITY").as_deref() == Ok("compact");
        let left_rail = std::env::var("QUILL_DEMO_FOLDER_RAIL").as_deref() == Ok("left");
        if theme_override.is_some() || glass_on || compact || left_rail {
            self.set_appearance(cx, |a| {
                if let Some(theme) = theme_override {
                    a.theme = theme;
                }
                if glass_on {
                    a.material = quill::glass::Material::Glass;
                }
                if compact {
                    a.density = quill::density::Density::Compact;
                }
                if left_rail {
                    a.folder_tabs_view = quill::folder_icons::FolderTabsView::Left;
                }
            });
        }
    }

    fn demo_ai_compose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_ai_demo_appearance(cx);
        let variant = std::env::var("QUILL_DEMO_AI").unwrap_or_default();
        if let Some(session) = self.demo_session.as_mut() {
            self.demo_ui.seq.store(session.last_seq, Ordering::SeqCst);
            seed_ai_compose(session, &self.demo_ui.seq, &self.demo_ui.sink);
            if matches!(
                variant.as_str(),
                "chat-style" | "chat-style-find" | "chat-style-composer"
            ) {
                session.payments.premium_option = Some(true);
            }
        }
        let draft = match variant.as_str() {
            "fix" | "loading" => TYPO_DRAFT,
            "style" | "waiting" | "about" | "button" | "chat-style" | "chat-style-find" => DRAFT,
            "chat-style-composer" => "Let's ship the release build tonight!",
            _ => SPANISH_DRAFT,
        };
        self.set_composer_markup(draft, window, cx);
        prefs::update(|prefs| {
            prefs.tooltip_hidden = variant != "button";
            prefs.style_tooltip_hidden = variant != "waiting";
        });
        if variant == "chat-style-composer" {
            self.demo_ai_chat_style_composer(cx);
            return;
        }
        if self.demo_ai_styles(&variant, window, cx) {
            return;
        }
        if variant == "button" {
            cx.notify();
            return;
        }
        if variant == "chat-style" {
            if let Some(session) = self.demo_session.as_mut()
                && let Some(chat_id) = session.open_chat_id()
            {
                session.messages.ai_compose.apply_chat_params_update(
                    chat_id.0,
                    Some(quill::ai_compose::TextCompositionParameters {
                        translate_to_language_code: String::new(),
                        style_name: "pirate".into(),
                        add_emojis: true,
                        fix_text: false,
                    }),
                );
            }
            self.open_ai_compose(window, cx);
            self.demo_ai_answer(Ok(text_result(
                "Ahoy crew! \u{26F5} Let's hoist sails for Thursday's launch — shout if anything blocks the deck!",
                None,
            )));
            cx.notify();
            return;
        }
        if variant == "chat-style-find" {
            self.open_ai_compose(window, cx);
            self.set_ai_compose_view(AiComposeView::FindStyle, cx);
            self.ai_compose.style_search.update(cx, |input, cx| {
                input.set_value("https://t.me/addstyle/pirate", window, cx);
            });
            cx.notify();
            return;
        }
        self.open_ai_compose(window, cx);
        match variant.as_str() {
            "waiting" => {}
            "about" => self.set_ai_compose_view(AiComposeView::About, cx),
            "loading" => {
                self.ai_compose_update(window, cx, |ai| ai.set_mode(AiComposeMode::Fix));
            }
            "style" => {
                self.ai_compose_update(window, cx, |ai| ai.select_style("pirate"));
                self.demo_ai_answer(Ok(text_result(
                    "Ahoy, crew!\nThe launch be sailin' to Thursday afternoon.\nSing out if aught be blockin' the review, arr!",
                    None,
                )));
            }
            "fix" => {
                self.ai_compose_update(window, cx, |ai| ai.set_mode(AiComposeMode::Fix));
                self.demo_ai_answer(Ok(fix_result()));
            }
            _ => {
                self.ai_compose_update(window, cx, |ai| ai.set_mode(AiComposeMode::Translate));
                self.ai_compose_update(window, cx, |ai| ai.set_translate_to("en"));
                if variant == "flood" {
                    self.demo_ai_answer(Err(AiBoxError::FloodPremium));
                } else {
                    self.demo_ai_answer(Ok(text_result(
                        "Hi team,\nthe launch moves to Thursday afternoon.\nLet me know if anything blocks the review.",
                        Some("Thursday afternoon"),
                    )));
                }
                if variant == "languages" {
                    self.set_ai_compose_view(AiComposeView::Languages, cx);
                }
            }
        }
        cx.notify();
    }

    fn demo_ai_chat_style_composer(&mut self, cx: &mut Context<Self>) {
        let dyn_sink: Arc<dyn DiagnosticSink> = self.demo_ui.sink.clone();
        if let Some(session) = self.demo_session.as_mut()
            && let Some(chat_id) = session.open_chat_id()
        {
            session.messages.ai_compose.apply_chat_params_update(
                chat_id.0,
                Some(quill::ai_compose::TextCompositionParameters {
                    translate_to_language_code: String::new(),
                    style_name: "pirate".into(),
                    add_emojis: true,
                    fix_text: false,
                }),
            );
            const CLEAN_TRANSCRIPT: &str =
                "also i reviewed the diff and left two notes on chat params";
            const FLOOD_TRANSCRIPT: &str = "yeah lets sync right after the wasm build passes";
            let samples = [
                (9001i64, "uh hey team should we push the launch to three pm"),
                (9002i64, CLEAN_TRANSCRIPT),
                (9003i64, FLOOD_TRANSCRIPT),
            ];
            for (id, transcript) in samples {
                let msg = serde_json::json!({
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
                                "duration": 9,
                                "waveform": "AAAAAA==",
                                "mime_type": "audio/ogg",
                                "speech_recognition_result": {
                                    "@type": "speechRecognitionResultText",
                                    "text": transcript
                                },
                                "voice": {
                                    "@type": "file",
                                    "id": id,
                                    "size": 120,
                                    "expected_size": 120,
                                    "local": {"@type": "localFile", "path": "", "can_be_downloaded": true, "can_be_deleted": false, "is_downloading_active": false, "is_downloading_completed": false, "download_offset": 0, "downloaded_prefix_size": 0, "downloaded_size": 0},
                                    "remote": {"@type": "remoteFile", "id": "R", "unique_id": "u", "is_uploading_active": false, "is_uploading_completed": true, "uploaded_size": 120}
                                }
                            },
                            "caption": {"@type": "formattedText", "text": "", "entities": []},
                            "is_listened": false
                        }
                    }
                })
                .to_string();
                if let Some(owned) =
                    quill::telegram::client::copy_and_parse(&msg, &self.demo_ui.seq, &dyn_sink)
                {
                    session.apply(owned);
                }
            }
            let r_clean = quill::ids::RequestId(7002);
            session.messages.ai_compose.begin_transcript_fix(
                chat_id,
                quill::ids::MessageId(9002),
                r_clean,
                CLEAN_TRANSCRIPT.to_string(),
            );
            session.messages.ai_compose.finish_transcript_fix(
                chat_id,
                quill::ids::MessageId(9002),
                r_clean,
                "Also, I reviewed the diff and left two notes on chat params.".into(),
                Vec::new(),
            );
            let r_flood = quill::ids::RequestId(7003);
            session.messages.ai_compose.begin_transcript_fix(
                chat_id,
                quill::ids::MessageId(9003),
                r_flood,
                FLOOD_TRANSCRIPT.to_string(),
            );
            session.messages.ai_compose.fail_transcript_fix(
                chat_id,
                quill::ids::MessageId(9003),
                r_flood,
                AiBoxError::FloodPremium,
            );
            let _ = session.messages.ai_compose.take_transcript_notices();
        }
        self.jump_to_latest_messages(cx);
        cx.notify();
    }
}
