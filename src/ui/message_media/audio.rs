//! Voice notes, music files, waveforms, seek bars and speech
//! transcription.

use super::document::disc_colors;
use super::scrubber::waveform_canvas;
use super::*;
use crate::ui::playback_state::SeekSite;
use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use quill::ai_compose::AiBoxError;
use quill::lang::{keys, tr, tr_with};
use quill::state::{TranscriptFixStage, TranscriptView};

/// Round video note. tdesktop paints `history/view/media` round video as a
/// circle (JPEG thumb, duration, play). Quill uses the same ffmpeg frames as
/// `messageVideo`, clipped to a circle. Diameter on screen is fixed; schema
/// `length` is the sender's pixel size, shown when the file is not local yet.
/// MED2: the transcription row under a voice/video note. When TDLib has
/// delivered a `speechRecognitionResult` (via `updateMessageContent`), the
/// transcript shows; otherwise the row offers a real `recognizeSpeech`
/// request — pending/error states are shown honestly, never faked.
pub(in crate::ui) fn transcription_row(
    chat_id: ChatId,
    message_id: MessageId,
    transcription: &Option<SpeechRecognition>,
    transcript_fix: Option<&TranscriptFixStage>,
    is_secret: bool,
    accent: Hsla,
    // The row already carries a [`transcribe_button`]: nothing to offer
    // until there is text or an error.
    inline_button: bool,
    // The transcript was closed again.
    closed: bool,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let row = message_id.0 as u64;
    if closed && matches!(transcription, Some(SpeechRecognition::Text { .. })) {
        if inline_button {
            return div().into_any_element();
        }
        return inline_link(("transcribe", row), tr(keys::Q_AV_TRANSCRIBE), accent)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.request_transcription(chat_id, message_id, cx);
            }))
            .into_any_element();
    }
    let nothing_yet = match transcription {
        None => true,
        Some(SpeechRecognition::Pending { partial_text }) => partial_text.is_empty(),
        _ => false,
    };
    // The server never holds a secret chat's audio, so it has nothing to
    // transcribe there.
    if (inline_button && nothing_yet) || (is_secret && transcription.is_none()) {
        return div().into_any_element();
    }
    match transcription {
        None => div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                inline_link(("transcribe", row), tr(keys::Q_AV_TRANSCRIBE), accent)
                    .tooltip(|window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tr(
                            keys::Q_AV_SEND_SPEECH_RECOGNITION_REQUEST_TO,
                        ))
                        .build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.request_transcription(chat_id, message_id, cx);
                    })),
            )
            .into_any_element(),
        Some(SpeechRecognition::Pending { partial_text }) => div()
            .text_xs()
            .opacity(0.7)
            .child(if partial_text.is_empty() {
                tr(keys::Q_AV_TRANSCRIBING).to_string()
            } else {
                tr_with(
                    keys::Q_AV_TRANSCRIBING_2,
                    &[("partial_text", &partial_text.to_string())],
                )
            })
            .into_any_element(),
        Some(SpeechRecognition::Text { text }) => {
            if is_secret {
                return div()
                    .text_sm()
                    .child(format!("“{text}”"))
                    .into_any_element();
            }
            match transcript_fix {
                None => {
                    let original = text.clone();
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap_1()
                        .child(div().text_sm().child(format!("“{text}”")))
                        .child(
                            div()
                                .id(("transcript-ai-fix", row))
                                .debug_selector(move || format!("transcript-ai-fix-{row}"))
                                .w_full()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_1()
                                .cursor_pointer()
                                .role(gpui_kit::Role::Button)
                                .aria_label(tr(keys::Q_AI_COMPOSE_SPEECH_CLEANUP))
                                .tab_index(0)
                                .text_xs()
                                .font_medium()
                                .text_color(accent)
                                .hover(|style| style.underline())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.request_transcript_ai_fix(
                                        chat_id,
                                        message_id,
                                        original.clone(),
                                        cx,
                                    );
                                }))
                                .child(
                                    div().flex_none().child(
                                        Icon::new(IconName::Sparkles)
                                            .size(px(12.))
                                            .text_color(accent),
                                    ),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(tr(keys::Q_AI_COMPOSE_SPEECH_CLEANUP)),
                                ),
                        )
                        .into_any_element()
                }
                Some(TranscriptFixStage::Fixing { original, .. }) => div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_1()
                    .child(div().text_sm().child(format!("“{original}”")))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .opacity(0.75)
                            .child(Spinner::new().xsmall().color(accent))
                            .child(tr(keys::Q_AI_COMPOSE_SPEECH_CLEANING)),
                    )
                    .into_any_element(),
                Some(TranscriptFixStage::Fixed {
                    original,
                    cleaned,
                    entities,
                    view,
                }) => {
                    let body = match view {
                        TranscriptView::Cleaned => {
                            if entities.is_empty() {
                                div()
                                    .text_sm()
                                    .child(format!("“{cleaned}”"))
                                    .into_any_element()
                            } else {
                                let revealed =
                                    crate::ui::message_text::revealed::Revealed::default();
                                let no_emoji = std::collections::HashMap::new();
                                crate::ui::message_text::rich_text_line(
                                    cleaned,
                                    entities,
                                    (chat_id.0, row),
                                    false,
                                    &revealed,
                                    px(13.5),
                                    &no_emoji,
                                    cx,
                                )
                            }
                        }
                        TranscriptView::Original => div()
                            .text_sm()
                            .child(format!("“{original}”"))
                            .into_any_element(),
                    };
                    let toggle_label = match view {
                        TranscriptView::Cleaned => tr(keys::Q_AI_COMPOSE_SPEECH_SHOW_ORIGINAL),
                        TranscriptView::Original => tr(keys::Q_AI_COMPOSE_SPEECH_SHOW_CLEANED),
                    };
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap_1()
                        .child(body)
                        .child(
                            inline_link(("transcript-ai-toggle", row), toggle_label, accent)
                                .debug_selector(move || format!("transcript-ai-toggle-{row}"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.toggle_transcript_ai_view(chat_id, message_id, cx);
                                })),
                        )
                        .into_any_element()
                }
                Some(TranscriptFixStage::Failed { original, error }) => {
                    let retry_text = original.clone();
                    let notice =
                        match error {
                            AiBoxError::FloodPremium => div()
                                .id(("transcript-ai-premium", row))
                                .debug_selector(move || format!("transcript-ai-premium-{row}"))
                                .w_full()
                                .min_w_0()
                                .flex()
                                .items_start()
                                .gap_1()
                                .cursor_pointer()
                                .role(gpui_kit::Role::Button)
                                .aria_label(tr(keys::Q_AI_COMPOSE_SPEECH_FLOOD_PREMIUM))
                                .tab_index(0)
                                .text_xs()
                                .font_medium()
                                .text_color(accent)
                                .hover(|style| style.underline())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_premium_at(
                                        quill::premium_hub::PremiumFeature::TextComposition,
                                        cx,
                                    );
                                }))
                                .child(div().pt(px(2.)).flex_none().child(
                                    Icon::new(IconName::Star).size(px(12.)).text_color(accent),
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(tr(keys::Q_AI_COMPOSE_SPEECH_FLOOD_PREMIUM)),
                                )
                                .into_any_element(),
                            _ => div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .text_xs()
                                .child(
                                    div()
                                        .opacity(0.7)
                                        .child(tr(keys::Q_AI_COMPOSE_SPEECH_CLEANUP_FAILED)),
                                )
                                .child(
                                    inline_link(
                                        ("transcript-ai-retry", row),
                                        tr(keys::Q_AV_RETRY),
                                        accent,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.request_transcript_ai_fix(
                                                chat_id,
                                                message_id,
                                                retry_text.clone(),
                                                cx,
                                            );
                                        },
                                    )),
                                )
                                .into_any_element(),
                        };
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap_1()
                        .child(div().text_sm().child(format!("“{original}”")))
                        .child(notice)
                        .into_any_element()
                }
            }
        }
        // A column, so a long error wraps inside the bubble instead of
        // running past its edge.
        Some(SpeechRecognition::Error { message }) => div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .items_start()
            .gap_1()
            .text_xs()
            .child(div().w_full().opacity(0.7).child(tr_with(
                keys::Q_AV_TRANSCRIPTION_FAILED,
                &[("message", &message.to_string())],
            )))
            .child(
                inline_link(("transcribe-retry", row), tr(keys::Q_AV_RETRY), accent).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.request_transcription(chat_id, message_id, cx);
                    }),
                ),
            )
            .into_any_element(),
    }
}

/// Telegram Desktop's transcribe button (`historyTranscribeSize`,
/// `historyTranscribeRadius`), right of a voice note's waveform.
const TRANSCRIBE_SIZE: (f32, f32) = (28., 22.);
/// `historyTranscribeSkip`: the gap between the waveform and the button.
const TRANSCRIBE_SKIP: f32 = 10.;

/// The width a voice row gives its transcribe button, its skip included.
pub(in crate::ui) fn transcribe_button_width() -> i32 {
    (TRANSCRIBE_SIZE.0 + TRANSCRIBE_SKIP) as i32
}

/// Offers `recognizeSpeech` for a voice note; spins while TDLib works.
fn transcribe_button(
    chat_id: ChatId,
    message_id: MessageId,
    pending: bool,
    // The note has its text: whether it is hidden now.
    text_hidden: Option<bool>,
    outgoing: bool,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    // What the press does, for the tooltip and the screen reader.
    let label = tr(match text_hidden {
        None => keys::Q_AV_TRANSCRIBE,
        Some(true) => keys::Q_AV_SHOW_TRANSCRIPT,
        Some(false) => keys::Q_AV_HIDE_TRANSCRIPT,
    });
    let hint = match text_hidden {
        None => tr(keys::Q_AV_SEND_SPEECH_RECOGNITION_REQUEST_TO),
        Some(_) => label,
    };
    let accent = bubble_accent(outgoing, cx);
    let fill = if outgoing {
        crate::ui::chat_palette::outgoing_ink().wash
    } else {
        accent.opacity(0.14)
    };
    div()
        .id(("transcribe", message_id.0 as u64))
        .debug_selector(move || format!("transcribe-{}", message_id.0))
        .flex_none()
        .ml(px(TRANSCRIBE_SKIP))
        .w(px(TRANSCRIBE_SIZE.0))
        .h(px(TRANSCRIBE_SIZE.1))
        .rounded(px(4.))
        .bg(fill)
        .flex()
        .items_center()
        .justify_center()
        .text_color(accent)
        .role(gpui_kit::Role::Button)
        .aria_label(label)
        .when(pending, |this| {
            this.child(
                gpui_kit::component::spinner::Spinner::new()
                    .xsmall()
                    .color(accent),
            )
        })
        .when(!pending, |this| {
            this.tab_index(0)
                .cursor_pointer()
                .hover(|style| style.opacity(0.8))
                .child(
                    Icon::new(gpui_kit::assets::IconName::Captions)
                        .size(px(16.))
                        .text_color(accent),
                )
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(hint).build(window, cx)
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.request_transcription(chat_id, message_id, cx);
                }))
        })
        .into_any_element()
}

/// Voice waveform bars at a fixed pitch (the record bar); the first
/// `played` fraction is drawn solid, the rest faded. Bubbles use
/// [`waveform_canvas`], which fills its row.
pub(in crate::ui) fn waveform_row(
    row_key: u64,
    bars: &[u8],
    color: Hsla,
    played: f32,
) -> impl IntoElement {
    let mut row = div()
        .id(("waveform", row_key))
        .flex()
        .items_center()
        .gap(px(2.))
        .h(px(24.));
    let shown: Vec<u8> = if bars.is_empty() {
        vec![6, 10, 14, 8, 12]
    } else {
        bars.iter().copied().take(48).collect()
    };
    let count = shown.len().max(1) as f32;
    for (index, bar) in shown.into_iter().enumerate() {
        let h = 3.0 + f32::from(bar.min(31)) * 0.65;
        let lit = (index as f32 + 0.5) / count <= played;
        row = row.child(
            div()
                .id(("wave-bar", row_key * 64 + index as u64))
                .w(px(2.))
                .h(px(h))
                .rounded_full()
                .bg(if lit { color } else { color.opacity(0.35) }),
        );
    }
    row
}

#[allow(clippy::too_many_arguments)]
pub(in crate::ui) fn voice_note_row(
    chat_id: ChatId,
    message_id: MessageId,
    outgoing: bool,
    is_secret: bool,
    note: &quill::telegram::envelope::VoiceNoteContent,
    transcript_fix: Option<&TranscriptFixStage>,
    transcript_closed: bool,
    files: &quill::state::FileMap,
    downloading: &quill::state::DownloadIntents,
    seek: &SeekBarView,
    // The bubble's room (plain bubbles have no padding to take off the
    // row's width) and the time footer's width, 0 when hidden.
    room: crate::ui::history::bubble_width::BubbleRoom,
    info_width: i32,
    upload: Option<UploadUi>,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let file_id = note.file_id;
    let downloading_now = file_is_downloading(file_id, files, downloading);
    let bars = voice::waveform_bars_from_bytes(&note.waveform);
    let listened = note.is_listened;
    let note_duration = f64::from(note.duration);
    let active = seek.slider.is_some();
    let accent = bubble_accent(outgoing, cx);
    // Phase 4.6: the active row shows elapsed / total (tdesktop-style).
    let total = format_voice_duration(note.duration);
    // The widest the status line gets ("played / total").
    let widest_status = format!("{total} / {total}");
    let meta = if let Some(upload) = upload {
        upload_status(upload.view)
    } else if downloading_now && !seek.is_playing {
        tr(keys::Q_AV_DOWNLOADING_4).to_string()
    } else if active {
        // Hovering the waveform shows the time under the pointer (tdesktop).
        format!(
            "{} / {total}",
            format_voice_duration(seek.label_secs() as i32)
        )
    } else {
        total
    };
    let unheard = !outgoing && !note.is_listened && !active;
    let (icon, label, ring) = if seek.is_playing {
        (
            gpui_kit::assets::IconName::Pause,
            tr(keys::MAC_MENU_PLAYER_PAUSE),
            None,
        )
    } else if downloading_now {
        (
            gpui_kit::assets::IconName::X,
            tr(keys::SR_MESSAGE_DOWNLOADING),
            Some(download_fraction(file_id, files)),
        )
    } else {
        (
            gpui_kit::assets::IconName::Play,
            tr(keys::Q_AV_PLAY_VOICE_MESSAGE),
            None,
        )
    };
    let row_key = message_id.0 as u64;
    // Telegram Desktop: an unplayed incoming note shows its whole
    // waveform in the active color; otherwise the played part does.
    let progress = if unheard { 1. } else { seek.fraction() as f32 };
    // The row is as wide as a full waveform (`Document::countOptimalSize`
    // for a voice note); the status label is the widest it gets.
    let status_width = crate::ui::history::bubble_width::longest_line_width(
        cx,
        &widest_status,
        px(12.),
        FontWeight::NORMAL,
        0,
    );
    // The button stays on a transcribed note: it closes the text.
    let offer = !is_secret && !matches!(note.transcription, Some(SpeechRecognition::Error { .. }));
    let pending = matches!(note.transcription, Some(SpeechRecognition::Pending { .. }));
    let width = crate::ui::history::bubble_width::voice_row_width(
        status_width,
        info_width,
        if offer { transcribe_button_width() } else { 0 },
        room,
    );
    div()
        .id(("voice-note", row_key))
        .mt_1()
        .flex()
        .flex_col()
        .gap_1()
        .w(width)
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(match upload {
                    Some(upload) => {
                        let (bg, fg) = disc_colors(outgoing, cx);
                        row_disc(row_key, upload, bg, fg, cx)
                    }
                    None => action_disc(("voice-play", row_key), outgoing, icon, ring, label, cx)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.press_media(file_id, cx, |this, cx| {
                                this.toggle_voice_playback(
                                    chat_id,
                                    message_id,
                                    file_id,
                                    listened,
                                    note_duration,
                                    cx,
                                );
                            });
                        }))
                        .into_any_element(),
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(match &seek.slider {
                            // The active note's waveform is its scrubber.
                            Some(slider) => AudioScrubber::new(
                                ("voice-scrubber", row_key),
                                slider,
                                ScrubberFace::Waveform(bars),
                                accent,
                                QuillApp::seek_hover_handler(SeekSite::Row, cx),
                            )
                            .progress(progress)
                            .hover(seek.hover)
                            .dragging(seek.dragging)
                            .into_any_element(),
                            None => waveform_canvas(bars, accent, progress).into_any_element(),
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .child(div().opacity(0.7).child(meta))
                                // Unheard incoming note: a small accent dot.
                                .when(unheard, |this| {
                                    this.child(div().size(px(6.)).rounded_full().bg(accent))
                                }),
                        ),
                )
                .when(offer, |this| {
                    this.child(transcribe_button(
                        chat_id,
                        message_id,
                        pending,
                        matches!(note.transcription, Some(SpeechRecognition::Text { .. }))
                            .then_some(transcript_closed),
                        outgoing,
                        cx,
                    ))
                }),
        )
        // MED1: speed + mute on the active row.
        .when(active, |this| {
            this.child(row_playback_controls(row_key, "voice", seek, accent, cx))
        })
        // MED2: transcription (schema 1.8.67 `speechRecognitionResult`
        // on `voiceNote`).
        .child(transcription_row(
            chat_id,
            message_id,
            &note.transcription,
            transcript_fix,
            is_secret,
            accent,
            true,
            transcript_closed,
            cx,
        ))
        .into_any_element()
}

pub(in crate::ui) fn audio_row(
    message: &quill::state::HistoryMessage,
    audio: &quill::telegram::envelope::AudioContent,
    files: &quill::state::FileMap,
    downloading: &quill::state::DownloadIntents,
    media_roots: &[PathBuf],
    seek: &SeekBarView,
    // The bubble's room: no bubble padding to leave out in the plain look.
    room: crate::ui::history::bubble_width::BubbleRoom,
    upload: Option<UploadUi>,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let (chat_id, message_id, outgoing) = (message.chat_id, message.id, message.is_outgoing);
    let file_id = audio.file_id;
    let downloading_now = file_is_downloading(file_id, files, downloading);
    let audio_duration = f64::from(audio.duration);
    let active = seek.slider.is_some();
    let accent = bubble_accent(outgoing, cx);
    let title = if !audio.title.is_empty() {
        audio.title.clone()
    } else if !audio.file_name.is_empty() {
        audio.file_name.clone()
    } else {
        tr(keys::Q_AV_AUDIO).to_string()
    };
    // Phase 4.6: the active row shows elapsed / total (tdesktop-style).
    let total = voice::format_voice_duration(audio.duration);
    let duration_label = if active {
        format!(
            "{} / {total}",
            voice::format_voice_duration(seek.label_secs() as i32)
        )
    } else {
        total
    };
    let meta = if let Some(upload) = upload {
        upload_status(upload.view)
    } else if downloading_now && !seek.is_playing {
        tr(keys::Q_AV_DOWNLOADING_4).to_string()
    } else if audio.performer.is_empty() {
        duration_label
    } else {
        format!("{} · {duration_label}", audio.performer)
    };
    let (icon, label, ring) = if seek.is_playing {
        (
            gpui_kit::assets::IconName::Pause,
            tr(keys::MAC_MENU_PLAYER_PAUSE),
            None,
        )
    } else if downloading_now {
        (
            gpui_kit::assets::IconName::X,
            tr(keys::SR_MESSAGE_DOWNLOADING),
            Some(download_fraction(file_id, files)),
        )
    } else {
        (gpui_kit::assets::IconName::Play, tr(keys::Q_AV_PLAY), None)
    };
    let row_key = message_id.0 as u64;
    let cover_id = audio.cover_file_id().unwrap_or(FileId(0));
    let cover = files
        .get(&cover_id.0)
        .and_then(|file| file.usable_path())
        .and_then(|path| sandboxed_display_path(path, media_roots));
    let play = cx.listener(move |this, _, _, cx| {
        this.press_media(file_id, cx, |this, cx| {
            this.toggle_audio_playback(chat_id, message_id, file_id, audio_duration, cx);
        });
    });
    // Album art, when there is one, carries the play glyph on a scrim;
    // otherwise the plain accent disc.
    let play_disc = match cover {
        Some(path) => div()
            .id(("audio-play", row_key))
            .relative()
            .size(px(44.))
            .flex_none()
            .rounded_md()
            .overflow_hidden()
            .role(gpui_kit::Role::Button)
            .aria_label(label)
            .tab_index(0)
            .cursor_pointer()
            .child(
                img(crate::ui::image_budget::sized_media(
                    &path,
                    (px(44.), px(44.)),
                    None,
                    crate::ui::image_budget::Fit::Cover,
                ))
                .id(("audio-cover", row_key))
                .size_full()
                .object_fit(ObjectFit::Cover),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(gpui_kit::black().opacity(0.35))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(icon).size(px(20.)).text_color(gpui_kit::white())),
            )
            .on_click(play),
        None => {
            action_disc(("audio-play", row_key), outgoing, icon, ring, label, cx).on_click(play)
        }
    };
    let disc = match upload {
        Some(upload) => {
            let (bg, fg) = disc_colors(outgoing, cx);
            row_disc(row_key, upload, bg, fg, cx)
        }
        None => play_disc.into_any_element(),
    };
    // `msgFileMinWidth` to `msgMaxWidth`; the title widens the row between.
    let (min_width, max_width) = crate::ui::history::bubble_width::file_row_bounds(room);
    div()
        .id(("audio", row_key))
        .mt_1()
        .flex()
        .flex_col()
        .gap_1()
        .min_w(min_width)
        .max_w(max_width)
        .child(
            div().flex().items_center().gap_3().child(disc).child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(div().text_sm().font_medium().truncate().child(title))
                    .child(div().text_xs().opacity(0.7).truncate().child(meta)),
            ),
        )
        .when_some(seek.slider.as_ref(), |this, slider| {
            this.child(
                AudioScrubber::new(
                    ("audio-scrubber", row_key),
                    slider,
                    ScrubberFace::Line,
                    accent,
                    QuillApp::seek_hover_handler(SeekSite::Row, cx),
                )
                .progress(seek.fraction() as f32)
                .hover(seek.hover)
                .dragging(seek.dragging),
            )
            // MED1: speed + mute on the active row.
            .child(row_playback_controls(row_key, "audio", seek, accent, cx))
        })
        .into_any_element()
}
