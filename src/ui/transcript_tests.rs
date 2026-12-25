//! The transcribe button on a transcribed note closes and reopens its text,
//! without asking TDLib again.
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use super::task_rig_tests::*;
use gpui_kit::TestAppContext;
use quill::ids::MessageId;
use serde_json::json;

#[gpui_kit::test]
fn a_second_press_closes_the_transcript(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    rig.open(GROUP);
    rig.take(
        json!({"@type": "updateNewMessage", "message": {"@type": "message",
        "id": 1_048_576, "chat_id": GROUP.0, "is_outgoing": false, "date": 1_790_000_000,
        "sender_id": {"@type": "messageSenderUser", "user_id": 81},
        "content": {"@type": "messageVoiceNote", "is_listened": true,
            "caption": {"@type": "formattedText", "text": "", "entities": []},
            "voice_note": {"@type": "voiceNote", "duration": 3, "waveform": "",
                "mime_type": "audio/ogg",
                "speech_recognition_result":
                    {"@type": "speechRecognitionResultText", "text": "hello there"},
                "voice": {"@type": "file", "id": 9, "size": 1, "expected_size": 1,
                    "local": {"@type": "localFile", "path": "", "can_be_downloaded": true,
                        "is_downloading_active": false, "is_downloading_completed": false},
                    "remote": {"@type": "remoteFile", "id": "", "unique_id": "v"}}}}}}),
    );
    let id = MessageId(1_048_576);
    let closed = |rig: &mut Live| {
        rig.app.read_with(&rig.vcx, |app, _| {
            app.session()
                .is_some_and(|s| s.messages.ai_compose.transcript_closed(GROUP, id))
        })
    };
    let press = |rig: &mut Live| {
        rig.app.update(&mut rig.vcx, |app, cx| {
            app.request_transcription(GROUP, id, cx)
        });
        frames(&mut rig.vcx);
    };
    press(&mut rig);
    assert!(closed(&mut rig));
    press(&mut rig);
    assert!(!closed(&mut rig));
    assert_eq!(rig.sent("recognizeSpeech").len(), 0);
}
