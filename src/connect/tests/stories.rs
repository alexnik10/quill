//! Connect-driver tests: stories.
use super::super::*;
use super::*;
use crate::diagnostics::DiagnosticSink;
use crate::diagnostics::MemorySink;
use crate::ids::{AccountKey, ChatId, MessageId};
use crate::platform::MemorySecretStore;
use crate::state::Session;
use crate::story_composer::StoryPrivacy;
use crate::telegram::client::copy_and_parse;
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

#[test]
fn driver_story_reaction_set_remove_and_gates() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    seed_ready_alice(&mut driver, &seq, &dyn_sink);

    // Unknown story: rejected.
    assert_eq!(
        driver.set_story_reaction(ChatId(7), 99, Some("❤")),
        Err(ConnectSendError::InvalidRequest)
    );

    seed_story(
        &mut driver,
        &seq,
        &dyn_sink,
        7,
        5,
        "storyContentPhoto",
        r#""chosen_reaction_type":null,"#,
    );
    // Live stories: `setStoryReaction` is not supported for live
    // stories (schema 1.8.67 line 13809).
    seed_story(&mut driver, &seq, &dyn_sink, 7, 6, "storyContentLive", "");
    assert_eq!(
        driver.set_story_reaction(ChatId(7), 6, Some("❤")),
        Err(ConnectSendError::InvalidRequest)
    );
    // Empty emoji: rejected.
    assert_eq!(
        driver.set_story_reaction(ChatId(7), 5, Some("  ")),
        Err(ConnectSendError::InvalidRequest)
    );

    let extra = driver
        .set_story_reaction(ChatId(7), 5, Some("❤"))
        .unwrap()
        .expect("react sends");
    let json = recorder
        .snapshot()
        .last()
        .cloned()
        .expect("setStoryReaction");
    let v: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["@type"], "setStoryReaction");
    assert_eq!(v["@extra"], extra.0.to_string());
    assert_eq!(v["story_poster_chat_id"], 7);
    assert_eq!(v["story_id"], 5);
    assert_eq!(v["reaction_type"]["@type"], "reactionTypeEmoji");
    assert_eq!(v["reaction_type"]["emoji"], "❤");
    assert_eq!(v["update_recent_reactions"], true);

    // Removing sends `reaction_type: null`.
    let remove_extra = driver
        .set_story_reaction(ChatId(7), 5, None)
        .unwrap()
        .expect("remove sends");
    let json = recorder
        .snapshot()
        .last()
        .cloned()
        .expect("remove reaction");
    let v: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["@type"], "setStoryReaction");
    assert_eq!(v["@extra"], remove_extra.0.to_string());
    assert_eq!(v["reaction_type"], Value::Null);

    // `updateStory` with a chosen reaction refreshes the cache (the
    // viewer reads `chosen_reaction_emoji` live from the cache).
    seed_story(
        &mut driver,
        &seq,
        &dyn_sink,
        7,
        5,
        "storyContentPhoto",
        r#""chosen_reaction_type":{"@type":"reactionTypeEmoji","emoji":"👍"},"#,
    );
    let story = driver.session.stories.stories.get(&(7, 5)).unwrap();
    assert_eq!(story.chosen_reaction_emoji(), Some("👍"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn driver_story_custom_emoji_reaction_gates() {
    // Phase 9.2+: the custom-emoji `setStoryReaction` driver mirrors
    // the emoji path's gates plus a positive-id check.
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    seed_ready_alice(&mut driver, &seq, &dyn_sink);

    // Unknown story: rejected.
    assert_eq!(
        driver.set_story_custom_emoji_reaction(ChatId(7), 99, 123),
        Err(ConnectSendError::InvalidRequest)
    );

    seed_story(
        &mut driver,
        &seq,
        &dyn_sink,
        7,
        5,
        "storyContentPhoto",
        r#""chosen_reaction_type":null,"#,
    );
    // Non-positive custom emoji id: rejected.
    assert_eq!(
        driver.set_story_custom_emoji_reaction(ChatId(7), 5, 0),
        Err(ConnectSendError::InvalidRequest)
    );
    // Live stories: rejected, like the emoji path.
    seed_story(&mut driver, &seq, &dyn_sink, 7, 6, "storyContentLive", "");
    assert_eq!(
        driver.set_story_custom_emoji_reaction(ChatId(7), 6, 123),
        Err(ConnectSendError::InvalidRequest)
    );

    let extra = driver
        .set_story_custom_emoji_reaction(ChatId(7), 5, 123)
        .unwrap()
        .expect("custom emoji reaction sends");
    let json = recorder
        .snapshot()
        .last()
        .cloned()
        .expect("setStoryReaction");
    let v: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["@type"], "setStoryReaction");
    assert_eq!(v["@extra"], extra.0.to_string());
    assert_eq!(v["story_poster_chat_id"], 7);
    assert_eq!(v["story_id"], 5);
    assert_eq!(v["reaction_type"]["@type"], "reactionTypeCustomEmoji");
    assert_eq!(v["reaction_type"]["custom_emoji_id"], "123");
    assert_eq!(v["update_recent_reactions"], true);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn driver_delete_story_gated_on_can_be_deleted() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    seed_ready_alice(&mut driver, &seq, &dyn_sink);

    assert_eq!(
        driver.delete_story(ChatId(7), 5),
        Err(ConnectSendError::InvalidRequest)
    );
    seed_story(&mut driver, &seq, &dyn_sink, 7, 5, "storyContentPhoto", "");
    assert_eq!(
        driver.delete_story(ChatId(7), 5),
        Err(ConnectSendError::InvalidRequest)
    );
    seed_story(
        &mut driver,
        &seq,
        &dyn_sink,
        7,
        6,
        "storyContentPhoto",
        r#""can_be_deleted":true,"#,
    );
    let extra = driver
        .delete_story(ChatId(7), 6)
        .unwrap()
        .expect("delete sends");
    let json = recorder.snapshot().last().cloned().expect("deleteStory");
    let v: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["@type"], "deleteStory");
    assert_eq!(v["@extra"], extra.0.to_string());
    assert_eq!(v["story_poster_chat_id"], 7);
    assert_eq!(v["story_id"], 6);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn driver_get_story_interactions_gates_and_dedupes() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    seed_ready_alice(&mut driver, &seq, &dyn_sink);

    // Uncached story and a story without `can_get_interactions` are
    // rejected.
    assert_eq!(
        driver.get_story_interactions(ChatId(7), 5, ""),
        Err(ConnectSendError::InvalidRequest)
    );
    seed_story(&mut driver, &seq, &dyn_sink, 7, 5, "storyContentPhoto", "");
    assert_eq!(
        driver.get_story_interactions(ChatId(7), 5, ""),
        Err(ConnectSendError::InvalidRequest)
    );
    seed_story(
        &mut driver,
        &seq,
        &dyn_sink,
        7,
        6,
        "storyContentPhoto",
        r#""can_get_interactions":true,"#,
    );
    driver.session.begin_story_viewers(7, 6);
    let extra = driver
        .get_story_interactions(ChatId(7), 6, "")
        .unwrap()
        .expect("getStoryInteractions sends");
    let json = recorder
        .snapshot()
        .last()
        .cloned()
        .expect("getStoryInteractions");
    let v: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["@type"], "getStoryInteractions");
    assert_eq!(v["@extra"], extra.0.to_string());
    assert_eq!(v["story_id"], 6);
    assert_eq!(v["offset"], "");
    assert_eq!(v["limit"], 50);
    // In-flight fetch dedupes to None (no second request).
    assert_eq!(driver.get_story_interactions(ChatId(7), 6, ""), Ok(None));
    // The panel is closed and reopened while that request is still out: the
    // new panel asks for its own first page instead of being held up by it.
    driver.session.clear_story_viewers();
    driver.session.begin_story_viewers(7, 6);
    let fresh = driver
        .get_story_interactions(ChatId(7), 6, "")
        .unwrap()
        .expect("the reopened panel sends");
    assert_ne!(fresh, extra);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn driver_report_story_gates_own_stories() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    seed_ready_alice(&mut driver, &seq, &dyn_sink);

    // Uncached and own (deletable) stories are not reportable.
    assert_eq!(
        driver.report_story(ChatId(7), 5, "", ""),
        Err(ConnectSendError::InvalidRequest)
    );
    seed_story(
        &mut driver,
        &seq,
        &dyn_sink,
        7,
        5,
        "storyContentPhoto",
        r#""can_be_deleted":true,"#,
    );
    assert_eq!(
        driver.report_story(ChatId(7), 5, "", ""),
        Err(ConnectSendError::InvalidRequest)
    );
    seed_story(&mut driver, &seq, &dyn_sink, 7, 6, "storyContentPhoto", "");
    let extra = driver.report_story(ChatId(7), 6, "", "").unwrap();
    let json = recorder.snapshot().last().cloned().expect("reportStory");
    let v: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["@type"], "reportStory");
    assert_eq!(v["@extra"], extra.0.to_string());
    assert_eq!(v["story_poster_chat_id"], 7);
    assert_eq!(v["story_id"], 6);
    assert_eq!(v["option_id"], "");
    assert_eq!(v["text"], "");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn driver_activate_story_stealth_mode_sends_and_dedupes() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    seed_ready_alice(&mut driver, &seq, &dyn_sink);

    let extra = driver
        .activate_story_stealth_mode()
        .expect("activateStoryStealthMode sends");
    let json = recorder
        .snapshot()
        .last()
        .cloned()
        .expect("activateStoryStealthMode");
    let v: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["@type"], "activateStoryStealthMode");
    assert_eq!(v["@extra"], extra.0.to_string());
    // The box asks once per press; a box opened after a closed one asks
    // for its own answer, so a second call sends too.
    let second = driver.activate_story_stealth_mode().expect("sends");
    assert_ne!(second, extra);
    driver
        .ingest(
            copy_and_parse(
                &format!(
                    r#"{{"@type":"error","@extra":"{}","code":400,"message":"PREMIUM_ACCOUNT_REQUIRED"}}"#,
                    extra.0
                ),
                &seq,
                &dyn_sink,
            )
            .unwrap(),
        )
        .unwrap();
    // The refusal is kept with the request it answers, for the box that
    // asked.
    assert_eq!(
        driver
            .session
            .stories
            .stealth_refusal
            .as_ref()
            .map(|(request, _)| *request),
        Some(extra)
    );
    let again = driver
        .activate_story_stealth_mode()
        .expect("sends again after the error");
    assert_ne!(again, extra);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn driver_manage_story_gated_on_cached_flags() {
    // Phase 9.5: `editStory` / `editStoryCover` need
    // `can_be_edited`; `setStoryPrivacySettings` needs
    // `can_set_privacy_settings` — both read from the cached
    // story, matching the delete_story gate pattern.
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    seed_ready_alice(&mut driver, &seq, &dyn_sink);

    seed_story(&mut driver, &seq, &dyn_sink, 7, 5, "storyContentPhoto", "");
    assert_eq!(
        driver.edit_story(ChatId(7), 5, None, None, Some("x")),
        Err(ConnectSendError::InvalidRequest)
    );
    assert_eq!(
        driver.edit_story_cover(ChatId(7), 5, 1.0),
        Err(ConnectSendError::InvalidRequest)
    );
    assert_eq!(
        driver.set_story_privacy_settings(ChatId(7), 5, StoryPrivacy::Everyone.settings_json(&[])),
        Err(ConnectSendError::InvalidRequest)
    );

    seed_story(
        &mut driver,
        &seq,
        &dyn_sink,
        7,
        6,
        "storyContentPhoto",
        r#""can_be_edited":true,"can_set_privacy_settings":true,"#,
    );
    let extra = driver
        .edit_story(ChatId(7), 6, None, None, Some("new"))
        .unwrap();
    let v: Value = serde_json::from_str(recorder.snapshot().last().unwrap()).unwrap();
    assert_eq!(v["@type"], "editStory");
    assert_eq!(v["@extra"], extra.0.to_string());
    assert!(v["content"].is_null());
    assert!(v["areas"].is_null());
    assert_eq!(v["caption"]["text"], "new");
    assert!(driver.session.stories.manage.is_pending());

    let extra = driver.edit_story_cover(ChatId(7), 6, 2.5).unwrap();
    let v: Value = serde_json::from_str(recorder.snapshot().last().unwrap()).unwrap();
    assert_eq!(v["@type"], "editStoryCover");
    assert_eq!(v["@extra"], extra.0.to_string());
    assert_eq!(v["cover_frame_timestamp"], 2.5);
    assert!(driver.session.stories.manage.is_pending());

    let extra = driver
        .set_story_privacy_settings(ChatId(7), 6, StoryPrivacy::Contacts.settings_json(&[]))
        .unwrap();
    let v: Value = serde_json::from_str(recorder.snapshot().last().unwrap()).unwrap();
    assert_eq!(v["@type"], "setStoryPrivacySettings");
    assert_eq!(v["@extra"], extra.0.to_string());
    assert_eq!(
        v["privacy_settings"]["@type"],
        "storyPrivacySettingsContacts"
    );
    assert!(driver.session.stories.manage.is_pending());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn driver_send_story_reply_uses_input_message_reply_to_story() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    seed_ready_alice(&mut driver, &seq, &dyn_sink);

    seed_story(&mut driver, &seq, &dyn_sink, 7, 5, "storyContentPhoto", "");
    // Not repliable and empty text are rejected.
    assert_eq!(
        driver.send_story_reply(ChatId(7), 5, "hello"),
        Err(ConnectSendError::InvalidRequest)
    );
    seed_story(
        &mut driver,
        &seq,
        &dyn_sink,
        7,
        6,
        "storyContentPhoto",
        r#""can_be_replied":true,"#,
    );
    assert_eq!(
        driver.send_story_reply(ChatId(7), 6, "   "),
        Err(ConnectSendError::InvalidRequest)
    );

    let extra = driver
        .send_story_reply(ChatId(7), 6, "Nice story!")
        .unwrap();
    let json = recorder.snapshot().last().cloned().expect("sendMessage");
    let v: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["@type"], "sendMessage");
    assert_eq!(v["@extra"], extra.0.to_string());
    assert_eq!(v["chat_id"], 7);
    assert_eq!(v["reply_to"]["@type"], "inputMessageReplyToStory");
    assert_eq!(v["reply_to"]["story_poster_chat_id"], 7);
    assert_eq!(v["reply_to"]["story_id"], 6);
    assert_eq!(v["input_message_content"]["text"]["text"], "Nice story!");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn driver_get_story_available_reactions_dedupes_and_caches() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    seed_ready_alice(&mut driver, &seq, &dyn_sink);

    let extra = driver
        .get_story_available_reactions()
        .unwrap()
        .expect("first call sends");
    let sent = recorder.snapshot().len();
    // In-flight duplicate is deduped.
    assert!(driver.get_story_available_reactions().unwrap().is_none());
    assert_eq!(recorder.snapshot().len(), sent);

    driver
            .ingest(
                copy_and_parse(
                    &format!(r#"{{"@type":"availableReactions","@extra":"{}","top_reactions":[{{"@type":"availableReaction","type":{{"@type":"reactionTypeEmoji","emoji":"❤"}},"needs_premium":false}}],"recent_reactions":[],"popular_reactions":[],"allow_custom_emoji":false,"are_tags":false,"unavailability_reason":null}}"#, extra.0),
                    &seq,
                    &dyn_sink,
                )
                .unwrap(),
            )
            .unwrap();
    let cached = driver.session.stories.available_reactions.items().to_vec();
    assert_eq!(cached.len(), 1);
    assert_eq!(
        cached[0].kind,
        crate::telegram::envelope::StoryAvailableReactionKind::Emoji("❤".into())
    );
    // The picker's stickers are asked for, to play them.
    let asked = |ty: &str| {
        recorder
            .snapshot()
            .iter()
            .filter(|json| json.contains(&format!("\"@type\":\"{ty}\"")))
            .count()
    };
    assert_eq!(asked("getEmojiReaction"), 1);
    // Cached: the list is not asked for again.
    let lists = asked("getStoryAvailableReactions");
    assert!(driver.get_story_available_reactions().unwrap().is_none());
    assert_eq!(asked("getStoryAvailableReactions"), lists);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn driver_fetch_story_custom_emoji_stickers_dedupes_and_caches() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    seed_ready_alice(&mut driver, &seq, &dyn_sink);

    // One uncached id → one request.
    let extra = driver
        .maybe_fetch_story_custom_emoji_stickers(&[123])
        .unwrap()
        .expect("first call sends");
    let json = recorder.snapshot().last().cloned().expect("sent");
    let v: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["@type"], "getCustomEmojiStickers");
    assert_eq!(v["@extra"], extra.0.to_string());
    assert_eq!(v["custom_emoji_ids"], serde_json::json!([123]));
    let sent = recorder.snapshot().len();
    // In-flight duplicate is deduped.
    assert!(
        driver
            .maybe_fetch_story_custom_emoji_stickers(&[123])
            .unwrap()
            .is_none()
    );
    assert_eq!(recorder.snapshot().len(), sent);
    // A fetch still out is not "settled": the viewer asks again for the
    // ids it switched to meanwhile.
    assert!(!driver.warm_story_custom_emoji_stickers(&[456]));
    assert_eq!(recorder.snapshot().len(), sent);

    // Cache path: ingest the stickers answer, then the same id is a no-op.
    driver
        .ingest(
            copy_and_parse(
                &format!(
                    r#"{{"@type":"stickers","@extra":"{}","stickers":[{{"@type":"sticker","id":"123","set_id":"0","width":100,"height":100,"emoji":"✨","format":{{"@type":"stickerFormatWebp"}},"full_type":{{"@type":"stickerFullTypeCustomEmoji","custom_emoji_id":"123"}},"thumbnail":null,"sticker":{{"@type":"file","id":77,"size":4,"expected_size":4,"local":{{"@type":"localFile","path":"","can_be_downloaded":true,"can_be_deleted":false,"is_downloading_active":false,"is_downloading_completed":false,"download_offset":0,"downloaded_prefix_size":0,"downloaded_size":0}},"remote":{{"@type":"remoteFile","id":"x","unique_id":"u","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":4}}}}}}]}}"#,
                    extra.0
                ),
                &seq,
                &dyn_sink,
            )
            .unwrap(),
        )
        .unwrap();
    assert!(
        driver
            .session
            .stories
            .custom_emoji_stickers
            .contains_key(&123)
    );
    assert!(
        driver
            .maybe_fetch_story_custom_emoji_stickers(&[123])
            .unwrap()
            .is_none()
    );
    assert!(
        driver.warm_story_custom_emoji_stickers(&[123]),
        "nothing left to fetch is settled"
    );
    assert_eq!(recorder.snapshot().len(), sent);

    // Cached metadata still needs its display file. The viewer uses the
    // automatic API, which dedupes before TDLib marks the download active.
    let display_file = driver.session.stories.custom_emoji_stickers[&123]
        .display_file_id()
        .unwrap();
    let download_extra = driver.download_file(display_file, 1).unwrap().unwrap();
    let requests = recorder.snapshot();
    let download: Value = serde_json::from_str(requests.last().unwrap()).unwrap();
    assert_eq!(download["@type"], "downloadFile");
    assert_eq!(download["file_id"], 77);
    assert_eq!(download["priority"], 1);
    assert!(driver.download_file(display_file, 1).unwrap().is_none());
    assert!(driver.session.media.downloads.user_count() == 0);
    assert_eq!(recorder.snapshot().len(), sent + 1);

    driver
        .ingest(
            copy_and_parse(
                &format!(
                    r#"{{"@type":"file","@extra":"{}","id":77,"size":4,"expected_size":4,"local":{{"@type":"localFile","path":"/tmp/custom-emoji.webp","can_be_downloaded":true,"can_be_deleted":true,"is_downloading_active":false,"is_downloading_completed":true,"download_offset":0,"downloaded_prefix_size":4,"downloaded_size":4}},"remote":{{"@type":"remoteFile","id":"x","unique_id":"u","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":4}}}}"#,
                    download_extra.0
                ),
                &seq,
                &dyn_sink,
            )
            .unwrap(),
        )
        .unwrap();
    assert_eq!(
        driver
            .session
            .media
            .files
            .get(&77)
            .and_then(|f| f.usable_path()),
        Some("/tmp/custom-emoji.webp")
    );
    assert!(driver.download_file(display_file, 1).unwrap().is_none());
    assert_eq!(recorder.snapshot().len(), sent + 1);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn driver_pin_and_unpin_chat_message_then_is_pinned_update() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    seed_ready_alice(&mut driver, &seq, &dyn_sink);

    let extra = driver
        .pin_chat_message(ChatId(7), MessageId(50), false)
        .unwrap();
    let json = recorder.snapshot().last().cloned().expect("pinChatMessage");
    let v: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["@type"], "pinChatMessage");
    assert_eq!(v["@extra"], extra.0.to_string());
    assert_eq!(v["chat_id"], 7);
    assert_eq!(v["message_id"], 50);
    assert_eq!(v["disable_notification"], false);
    assert_eq!(v["only_for_self"], false);
    assert!(!json.contains("unpinAllChatMessages"));

    driver
        .ingest(
            copy_and_parse(
                &format!(r#"{{"@type":"ok","@extra":"{}"}}"#, extra.0),
                &seq,
                &dyn_sink,
            )
            .unwrap(),
        )
        .unwrap();
    driver
        .ingest(
            copy_and_parse(
                r#"{"@type":"updateMessageIsPinned","chat_id":7,"message_id":50,"is_pinned":true}"#,
                &seq,
                &dyn_sink,
            )
            .unwrap(),
        )
        .unwrap();
    let pinned = driver
        .session
        .histories
        .get(&7)
        .unwrap()
        .messages
        .get(&50)
        .unwrap();
    assert!(pinned.is_pinned);

    let unpin_extra = driver.unpin_chat_message(ChatId(7), MessageId(50)).unwrap();
    let unpin_json = recorder
        .snapshot()
        .last()
        .cloned()
        .expect("unpinChatMessage");
    let v: Value = serde_json::from_str(&unpin_json).unwrap();
    assert_eq!(v["@type"], "unpinChatMessage");
    assert_eq!(v["@extra"], unpin_extra.0.to_string());
    assert_eq!(v["chat_id"], 7);
    assert_eq!(v["message_id"], 50);

    driver
        .ingest(
            copy_and_parse(
                &format!(r#"{{"@type":"ok","@extra":"{}"}}"#, unpin_extra.0),
                &seq,
                &dyn_sink,
            )
            .unwrap(),
        )
        .unwrap();
    driver
            .ingest(
                copy_and_parse(
                    r#"{"@type":"updateMessageIsPinned","chat_id":7,"message_id":50,"is_pinned":false}"#,
                    &seq,
                    &dyn_sink,
                )
                .unwrap(),
            )
            .unwrap();
    let cleared = driver
        .session
        .histories
        .get(&7)
        .unwrap()
        .messages
        .get(&50)
        .unwrap();
    assert!(!cleared.is_pinned);
    let _ = std::fs::remove_dir_all(&dir);
}

/// stories-live-play: `join_live_story` sends `getGroupCall` for the live
/// story's group call and records the pending join; the ingest pump then
/// issues `joinLiveStory` once the `groupCall` answer has created the
/// unjoined tracker. Gates: unknown story, non-live story, and a second
/// join while one is pending are all refused.
#[test]
fn driver_join_live_story_two_step_and_gates() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    seed_ready_alice(&mut driver, &seq, &dyn_sink);
    driver.set_call_engine(Box::new(crate::calls::engine::MockEngine::new()));

    // Unknown story: rejected.
    assert_eq!(
        driver.join_live_story(ChatId(7), 99),
        Err(ConnectSendError::InvalidRequest)
    );

    // Non-live story: rejected.
    seed_story(&mut driver, &seq, &dyn_sink, 7, 5, "storyContentPhoto", "");
    assert_eq!(
        driver.join_live_story(ChatId(7), 5),
        Err(ConnectSendError::InvalidRequest)
    );

    // Live story (group_call_id rides in the content object): sends
    // getGroupCall and records the pending join.
    driver
        .ingest(
            copy_and_parse(
                r#"{"@type":"story","id":6,"poster_chat_id":7,"date":1700000000,"content":{"@type":"storyContentLive","group_call_id":4242,"is_rtmp_stream":false},"caption":{"@type":"formattedText","text":"","entities":[]}}"#,
                &seq,
                &dyn_sink,
            )
            .unwrap(),
        )
        .unwrap();
    // Failed fetch clears the intent so the next tap can retry.
    let failed = driver.join_live_story(ChatId(7), 6).unwrap();
    driver
        .ingest(
            copy_and_parse(
                &format!(
                    r#"{{"@type":"error","@extra":"{}","code":400,"message":"GROUPCALL_INVALID"}}"#,
                    failed.0
                ),
                &seq,
                &dyn_sink,
            )
            .unwrap(),
        )
        .unwrap();
    assert_eq!(driver.session.calls.pending_live_story_join, None);
    let extra = driver.join_live_story(ChatId(7), 6).unwrap();
    let get = sent_request(&recorder, "getGroupCall");
    assert_eq!(get["group_call_id"], 4242);
    assert_eq!(get["@extra"], extra.0.to_string());
    let intent = driver
        .session
        .calls
        .pending_live_story_join
        .expect("pending live-story join recorded");
    assert_eq!(intent.group_call_id, 4242);
    assert_eq!(intent.request, extra);

    // Second join while one is pending: rejected.
    assert_eq!(
        driver.join_live_story(ChatId(7), 6),
        Err(ConnectSendError::InvalidRequest)
    );

    // The `groupCall` answer creates the unjoined tracker; the pump then
    // issues `joinLiveStory` for the pending live-story join (with the
    // mock engine's payload).
    driver
        .ingest(
            copy_and_parse(
                r#"{"@type":"updateGroupCall","group_call":{"@type":"groupCall","id":4242,"title":"Live","is_active":true,"is_video_chat":true,"is_live_story":true,"is_rtmp_stream":false,"is_joined":false,"need_rejoin":false,"participant_count":3}}"#,
                &seq,
                &dyn_sink,
            )
            .unwrap(),
        )
        .unwrap();
    // One more ingest in case the answer applied after the pump section.
    driver
        .ingest(
            copy_and_parse(
                r#"{"@type":"updateOption","name":"my_id","value":{"@type":"optionValueInteger","value":1}}"#,
                &seq,
                &dyn_sink,
            )
            .unwrap(),
        )
        .unwrap();
    let join = sent_request(&recorder, "joinLiveStory");
    assert_eq!(join["group_call_id"], 4242);
    assert_eq!(driver.session.calls.pending_live_story_join, None);
    assert!(
        driver
            .session
            .calls
            .story_stream
            .as_ref()
            .is_some_and(|call| call.is_live_story)
    );
    assert!(driver.session.calls.active_group_call.is_none());
    // Reconnect uses the same live-story method, not joinVideoChat.
    if let Some(call) = driver.session.calls.story_stream.as_mut() {
        call.rejoin.want();
    }
    driver.maybe_auto_rejoin_group_call().unwrap();
    let retry = sent_request(&recorder, "joinLiveStory");
    assert_eq!(retry["group_call_id"], 4242);
    assert!(
        recorder
            .snapshot()
            .iter()
            .all(|json| !json.contains("joinVideoChat"))
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn driver_b14_close_friends_hide_profile_and_share() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    seed_ready_alice(&mut driver, &seq, &dyn_sink);

    // getCloseFriends is deduped while in flight.
    assert!(driver.get_close_friends().unwrap().is_some());
    assert_eq!(driver.get_close_friends(), Ok(None));
    let v: Value = serde_json::from_str(&recorder.snapshot().last().cloned().unwrap()).unwrap();
    assert_eq!(v["@type"], "getCloseFriends");

    // setCloseFriends carries the ids on the request until `ok`.
    driver.set_close_friends(&[4, 8]).unwrap();
    let v: Value = serde_json::from_str(&recorder.snapshot().last().cloned().unwrap()).unwrap();
    assert_eq!(v["@type"], "setCloseFriends");
    assert_eq!(v["user_ids"], serde_json::json!([4, 8]));
    let extra = v["@extra"].as_str().unwrap_or_default();
    assert!(
        driver
            .session
            .requests
            .pending
            .values()
            .any(|p| p.user_ids() == Some(&[4, 8][..]) && p.id.0.to_string() == extra)
    );

    // Hide / unhide.
    driver
        .set_chat_active_stories_list(ChatId(7), true)
        .unwrap();
    let v: Value = serde_json::from_str(&recorder.snapshot().last().cloned().unwrap()).unwrap();
    assert_eq!(v["@type"], "setChatActiveStoriesList");
    assert_eq!(v["story_list"]["@type"], "storyListArchive");
    assert_eq!(
        driver.set_chat_active_stories_list(ChatId(999), true),
        Err(ConnectSendError::InvalidRequest)
    );

    // Post to profile needs the cached flag.
    seed_story(&mut driver, &seq, &dyn_sink, 7, 5, "storyContentPhoto", "");
    assert_eq!(
        driver.toggle_story_is_posted_to_chat_page(ChatId(7), 5, true),
        Err(ConnectSendError::InvalidRequest)
    );
    seed_story(
        &mut driver,
        &seq,
        &dyn_sink,
        7,
        6,
        "storyContentPhoto",
        r#""can_toggle_is_posted_to_chat_page":true,"can_be_forwarded":true,"#,
    );
    driver
        .toggle_story_is_posted_to_chat_page(ChatId(7), 6, true)
        .unwrap();
    let v: Value = serde_json::from_str(&recorder.snapshot().last().cloned().unwrap()).unwrap();
    assert_eq!(v["@type"], "toggleStoryIsPostedToChatPage");
    assert_eq!(v["is_posted_to_chat_page"], true);

    // Share: only forwardable stories go out as `inputMessageStory`.
    let options = crate::composer::SendOptions::default();
    assert_eq!(
        driver.share_story_to_chat(ChatId(7), ChatId(7), 5, &options),
        Err(ConnectSendError::InvalidRequest)
    );
    driver
        .share_story_to_chat(ChatId(7), ChatId(7), 6, &options)
        .unwrap();
    let v: Value = serde_json::from_str(&recorder.snapshot().last().cloned().unwrap()).unwrap();
    assert_eq!(v["@type"], "sendMessage");
    assert_eq!(v["input_message_content"]["@type"], "inputMessageStory");
    assert_eq!(v["input_message_content"]["story_id"], 6);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_refused_tray_refresh_stays_queued_until_it_is_sent() {
    let mut h = super::live_story::harness();
    h.driver.session.stories.tray_refresh.insert(7);
    h.recorder.refuse_sends(true);
    h.driver.refresh_story_trays();
    assert_eq!(h.sent("getChatActiveStories"), 0);
    assert!(h.driver.session.stories.tray_refresh.contains(&7));
    h.recorder.refuse_sends(false);
    h.driver.refresh_story_trays();
    assert_eq!(h.sent("getChatActiveStories"), 1);
    assert!(h.driver.session.stories.tray_refresh.is_empty());
}

/// The tray refresh goes out as the update that queued it lands, and a
/// refused one waits for the next ingest, not for a frame.
#[test]
fn a_posted_story_refreshes_its_tray_as_the_update_lands() {
    let mut h = super::live_story::harness();
    let update = r#"{"@type":"updateStoryPostSucceeded","story":{"@type":"story","id":7,"poster_chat_id":11,"date":1,"content":{"@type":"storyContentUnsupported"},"caption":{"@type":"formattedText","text":"","entities":[]}},"old_story_id":6}"#;
    h.recorder.refuse_sends(true);
    h.ingest(update);
    assert_eq!(h.sent("getChatActiveStories"), 0);
    assert!(h.driver.session.stories.tray_refresh.contains(&11));
    h.recorder.refuse_sends(false);
    h.ingest(r#"{"@type":"updateOption","name":"x","value":{"@type":"optionValueEmpty"}}"#);
    assert_eq!(h.sent("getChatActiveStories"), 1);
    assert!(h.driver.session.stories.tray_refresh.is_empty());
}

/// r2-05 (13-047): a `getStory` send that is refused is a failed ask, so a
/// story open waiting for it is dropped instead of waiting for good.
#[test]
fn a_refused_get_story_send_starts_the_retry_clock() {
    let store = MemorySecretStore::new();
    let (_dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    seed_ready_alice(&mut driver, &seq, &dyn_sink);
    recorder.refuse_sends(true);
    assert!(driver.get_story_now(ChatId(7), 9).is_err());
    assert!(
        driver.session.stories.story_fetch.retry((7, 9)).is_some(),
        "the open sees a failed ask"
    );
    recorder.refuse_sends(false);
    assert_eq!(
        driver.get_story(ChatId(7), 9),
        Ok(None),
        "held back while the clock runs"
    );
    assert!(driver.get_story_now(ChatId(7), 9).unwrap().is_some());
}

#[test]
fn story_reaction_options_come_only_from_the_request_that_asked() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    seed_ready_alice(&mut driver, &seq, &dyn_sink);
    let payload = |extra: &str| {
        format!(
            r#"{{"@type":"availableReactions","@extra":"{extra}","top_reactions":[{{"@type":"availableReaction","type":{{"@type":"reactionTypeEmoji","emoji":"❤"}},"needs_premium":false}}],"recent_reactions":[],"popular_reactions":[],"allow_custom_emoji":false,"are_tags":false,"unavailability_reason":null}}"#
        )
    };
    // An answer nobody asked for is not stored.
    driver
        .ingest(copy_and_parse(&payload("999"), &seq, &dyn_sink).unwrap())
        .unwrap();
    assert!(
        driver
            .session
            .stories
            .available_reactions
            .items()
            .is_empty()
    );
    // A refused ask is failed, and the next open asks again.
    let extra = driver.get_story_available_reactions().unwrap().unwrap();
    driver
        .ingest(
            copy_and_parse(
                &format!(
                    r#"{{"@type":"error","@extra":"{}","code":500,"message":"BOOM"}}"#,
                    extra.0
                ),
                &seq,
                &dyn_sink,
            )
            .unwrap(),
        )
        .unwrap();
    assert!(driver.session.stories.available_reactions.error().is_some());
    assert!(driver.get_story_available_reactions().unwrap().is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Telegram Desktop `Reactions::ready` preloads the heart: its stickers are
/// asked for as a story opens, once.
#[test]
fn driver_open_story_asks_for_the_hearts_stickers_once() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    seed_ready_alice(&mut driver, &seq, &dyn_sink);

    driver.open_story(ChatId(7), 1).unwrap();
    driver.open_story(ChatId(7), 2).unwrap();
    let asked = recorder
        .snapshot()
        .iter()
        .filter(|line| line.contains("getEmojiReaction") && line.contains('\u{2764}'))
        .count();
    assert_eq!(asked, 1);
    let _ = std::fs::remove_dir_all(&dir);
}
