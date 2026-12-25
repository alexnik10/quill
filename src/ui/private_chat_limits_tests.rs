//! What a secret chat and Saved Messages do not take is not offered there.
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use super::task_rig_tests::*;
use gpui_kit::TestAppContext;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use quill::ids::ChatId;
use serde_json::json;

const SAVED: ChatId = ChatId(81);
const SECRET: ChatId = ChatId(-2_000_000_001);
const PERSON: ChatId = ChatId(82);

/// Saved Messages (the viewer is user 81), a person and a secret chat.
fn rig(cx: &mut TestAppContext) -> Live {
    let mut rig = Live::new(cx);
    rig.take(json!({"@type": "updateOption", "name": "my_id",
        "value": {"@type": "optionValueInteger", "value": "81"}}));
    for (chat, user) in [(SAVED, 81), (PERSON, 82)] {
        rig.take(
            json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": chat.0,
            "title": "Chat", "unread_count": 0,
            "type": {"@type": "chatTypePrivate", "user_id": user}}}),
        );
    }
    rig.take(
        json!({"@type": "updateSecretChat", "secret_chat": {"@type": "secretChat", "id": 1,
        "user_id": 82, "state": {"@type": "secretChatStateReady"}, "is_outbound": true,
        "key_hash": "", "layer": 144}}),
    );
    rig.take(
        json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": SECRET.0,
        "title": "Secret", "unread_count": 0,
        "type": {"@type": "chatTypeSecret", "secret_chat_id": 1, "user_id": 82}}}),
    );
    rig
}

/// (heard once, scheduled) in `chat`.
fn takes(rig: &mut Live, chat: ChatId) -> (bool, bool) {
    rig.open(chat);
    rig.app.read_with(&rig.vcx, |app, _| {
        (
            app.once_allowed_in(Some(chat)),
            app.open_chat_takes_scheduled(),
        )
    })
}

#[gpui_kit::test]
fn once_and_schedule_follow_the_chat(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    assert_eq!(takes(&mut rig, PERSON), (true, true));
    // tdesktop `setTTLFilter`: not to oneself.
    assert_eq!(takes(&mut rig, SAVED), (false, true));
    // Schema: a secret chat takes no scheduled message.
    assert_eq!(takes(&mut rig, SECRET), (false, false));
}

/// tdesktop `SendMenu::Type::Reminder`: Saved Messages has no silent send.
#[gpui_kit::test]
fn the_send_menu_offers_only_what_the_chat_takes(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let menu = |rig: &mut Live, chat: ChatId| {
        rig.open(chat);
        let app = rig.app.clone();
        typed(&app, &mut rig.vcx, "x");
        let at = rig
            .vcx
            .update(|window, _| window.find("composer-send").bounds().center());
        rig.vcx.simulate_mouse_down(
            at,
            gpui_kit::MouseButton::Right,
            gpui_kit::Modifiers::default(),
        );
        rig.vcx.simulate_mouse_up(
            at,
            gpui_kit::MouseButton::Right,
            gpui_kit::Modifiers::default(),
        );
        frames(&mut rig.vcx);
        let shown = |label: &'static str, rig: &mut Live| {
            rig.vcx
                .update(|window, _| window.try_find_by_label(label).is_some())
        };
        let silent = shown(quill::lang::tr(quill::lang::keys::SEND_SILENT_MESSAGE), rig);
        let schedule = [
            quill::schedule::ScheduleKind::Schedule,
            quill::schedule::ScheduleKind::Reminder,
        ]
        .into_iter()
        .any(|kind| shown(kind.menu_label(false), rig));
        rig.vcx.simulate_keystrokes("escape");
        frames(&mut rig.vcx);
        (silent, schedule)
    };
    assert_eq!(menu(&mut rig, PERSON), (true, true));
    assert_eq!(menu(&mut rig, SAVED), (false, true));
    assert_eq!(menu(&mut rig, SECRET), (true, false));
}

/// Nothing to transcribe where the server holds no audio.
#[gpui_kit::test]
fn a_secret_voice_message_offers_no_transcript(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let voice = |chat: ChatId| {
        json!({"@type": "updateNewMessage", "message": {"@type": "message",
            "id": 1_048_576, "chat_id": chat.0, "is_outgoing": false, "date": 1_790_000_000,
            "sender_id": {"@type": "messageSenderUser", "user_id": 82},
            "content": {"@type": "messageVoiceNote", "is_listened": true,
                "caption": {"@type": "formattedText", "text": "", "entities": []},
                "voice_note": {"@type": "voiceNote", "duration": 3, "waveform": "",
                    "mime_type": "audio/ogg",
                    "voice": {"@type": "file", "id": 9, "size": 1, "expected_size": 1,
                        "local": {"@type": "localFile", "path": "", "can_be_downloaded": true,
                            "is_downloading_active": false, "is_downloading_completed": false},
                        "remote": {"@type": "remoteFile", "id": "", "unique_id": "v"}}}}}})
    };
    let offered = |rig: &mut Live, chat: ChatId| {
        rig.open(chat);
        let message = voice(chat)["message"].clone();
        rig.answer(
            "getChatHistory",
            json!({"@type": "messages", "total_count": 1, "messages": [message]}),
        );
        rig.vcx.debug_bounds("transcribe-1048576").is_some()
    };
    assert!(offered(&mut rig, PERSON));
    assert!(!offered(&mut rig, SECRET));
}
