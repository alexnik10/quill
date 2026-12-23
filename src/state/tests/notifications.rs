//! State reducer tests: notifications.
use super::common::*;
use super::*;
use crate::state::fetch::Fetch;

#[test]
fn notification_settings_mute_and_unmute() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNewChat","chat":{"id":7,"title":"m","type":{"@type":"chatTypePrivate","user_id":7},"unread_count":0,"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":false,"mute_for":2147483647,"use_default_sound":true,"sound_id":"0","use_default_show_preview":true,"show_preview":false,"use_default_mute_stories":true,"mute_stories":false,"use_default_story_sound":true,"story_sound_id":"0","use_default_show_story_poster":true,"show_story_poster":false,"use_default_disable_pinned_message_notifications":true,"disable_pinned_message_notifications":false,"use_default_disable_mention_notifications":true,"disable_mention_notifications":false}}}"#,
    );
    let chat = session.chats.get(&7).unwrap();
    assert!(chat.is_muted());
    assert!(chat.notification_settings.is_muted_forever());
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateChatNotificationSettings","chat_id":7,"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":false,"mute_for":0,"use_default_sound":true,"sound_id":"0","use_default_show_preview":true,"show_preview":false,"use_default_mute_stories":true,"mute_stories":false,"use_default_story_sound":true,"story_sound_id":"0","use_default_show_story_poster":true,"show_story_poster":false,"use_default_disable_pinned_message_notifications":true,"disable_pinned_message_notifications":false,"use_default_disable_mention_notifications":true,"disable_mention_notifications":false}}"#,
    );
    assert!(!session.chats.get(&7).unwrap().is_muted());
}

/// Sweep r4-03 round 2 (item 14): a `chat` object asked before a
/// notification save and answered after it does not put the old settings
/// back while the save is out.
#[test]
fn a_chat_object_answered_during_a_notification_save_keeps_the_saved_settings() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    let new_chat = r#"{"@type":"updateNewChat","chat":{"id":7,"title":"m","type":{"@type":"chatTypePrivate","user_id":7},"unread_count":0,"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":false,"mute_for":0,"use_default_sound":true,"sound_id":"0","use_default_show_preview":true,"show_preview":false,"use_default_mute_stories":true,"mute_stories":false,"use_default_story_sound":true,"story_sound_id":"0","use_default_show_story_poster":true,"show_story_poster":false,"use_default_disable_pinned_message_notifications":true,"disable_pinned_message_notifications":false,"use_default_disable_mention_notifications":true,"disable_mention_notifications":false}}}"#;
    apply_json(&mut session, &seq, &sink, new_chat);
    let muted = crate::telegram::envelope::ChatNotificationSettings::default()
        .with_mute_for(crate::telegram::envelope::MUTE_FOREVER);
    session.show_chat_save(ChatId(7), RequestId(1), &muted);
    assert!(session.chats.get(&7).unwrap().is_muted());
    apply_json(&mut session, &seq, &sink, new_chat);
    assert!(
        session.chats.get(&7).unwrap().is_muted(),
        "the old answer does not undo the save"
    );
}

#[test]
fn scope_mute_default_suppresses_toast_and_sound() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    // A group chat that keeps the default mute setting.
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNewChat","chat":{"id":14,"title":"Demo group","type":{"@type":"chatTypeSupergroup","supergroup_id":14,"is_channel":false},"unread_count":0}}"#,
    );
    assert!(!session.chats.get(&14).unwrap().is_muted());
    // The GroupChats scope is muted "Forever" (as if set through the
    // scope-defaults dialog).
    let extra = session.request_for_scope(
        RequestPurpose::GetScopeNotificationSettings,
        NotificationSettingsScope::GroupChats,
    );
    session
        .settings
        .scope_notification_settings
        .begin(NotificationSettingsScope::GroupChats, extra);
    apply_json(
        &mut session,
        &seq,
        &sink,
        &scope_settings_json(&extra.0.to_string(), 2147483647, true),
    );
    // App in background: the message would normally notify…
    session.app_active = false;
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNewMessage","message":{"id":42,"chat_id":14,"is_outgoing":false,"content":{"@type":"messageText","text":{"@type":"formattedText","text":"hey","entities":[]}}}}"#,
    );
    // …but the scope default mute suppresses both the toast and the sound.
    assert!(session.settings.pending_notifications.is_empty());
    assert!(session.settings.pending_sound_plays.is_empty());
    let chat = session.chats.get(&14).unwrap();
    assert!(session.effective_muted(chat));
    assert!(session.notification_sound_for(chat).is_none());
    // Clearing the scope mute restores the toast and a sound decision.
    let extra = session.request_for_scope(
        RequestPurpose::GetScopeNotificationSettings,
        NotificationSettingsScope::GroupChats,
    );
    session
        .settings
        .scope_notification_settings
        .begin(NotificationSettingsScope::GroupChats, extra);
    apply_json(
        &mut session,
        &seq,
        &sink,
        &scope_settings_json(&extra.0.to_string(), 0, true),
    );
    let chat = session.chats.get(&14).unwrap();
    assert!(!session.effective_muted(chat));
    // App background, unmuted, default sound → the app default tone.
    assert_eq!(
        session.notification_sound_for(chat),
        Some(notify::NotificationSoundKind::Default)
    );
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNewMessage","message":{"id":43,"chat_id":14,"is_outgoing":false,"content":{"@type":"messageText","text":{"@type":"formattedText","text":"hey again","entities":[]}}}}"#,
    );
    assert_eq!(session.settings.pending_notifications.len(), 1);
    assert_eq!(
        session.settings.pending_notifications[0].sound,
        Some(notify::NotificationSoundKind::Default)
    );
}

#[test]
fn scope_show_preview_does_not_hide_desktop_text() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNewChat","chat":{"id":14,"title":"Demo group","type":{"@type":"chatTypeSupergroup","supergroup_id":14,"is_channel":false},"unread_count":0}}"#,
    );
    // Scope fetched with message previews off.
    let extra = session.request_for_scope(
        RequestPurpose::GetScopeNotificationSettings,
        NotificationSettingsScope::GroupChats,
    );
    session
        .settings
        .scope_notification_settings
        .begin(NotificationSettingsScope::GroupChats, extra);
    apply_json(
        &mut session,
        &seq,
        &sink,
        &scope_settings_json(&extra.0.to_string(), 0, false),
    );
    session.app_active = false;
    // The scope's `show_preview` governs mobile pushes; tdesktop's toast
    // follows only its own Name/Text setting, so the text still shows.
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNewMessage","message":{"id":42,"chat_id":14,"is_outgoing":false,"content":{"@type":"messageText","text":{"@type":"formattedText","text":"secret text","entities":[]}}}}"#,
    );
    assert_eq!(session.settings.pending_notifications.len(), 1);
    assert_eq!(
        session.settings.pending_notifications[0].for_display().body,
        "secret text"
    );
    let chat = session.chats.get(&14).unwrap();
    assert!(!session.effective_preview_allowed(chat));
}

#[test]
fn failed_scope_settings_fetch_retries() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    let extra = session.request_for_scope(
        RequestPurpose::GetScopeNotificationSettings,
        NotificationSettingsScope::GroupChats,
    );
    // `maybe_fetch_scope_notification_settings` marks the scope in-flight
    // when it sends the request.
    session
        .settings
        .scope_notification_settings
        .begin(NotificationSettingsScope::GroupChats, extra);
    // TDLib answers with an error.
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"error","code":500,"message":"CANARY_SCOPE_ERR","@extra":"{}"}}"#,
            extra.0
        ),
    );
    assert!(
        session
            .settings
            .scope_notification_settings
            .error(&NotificationSettingsScope::GroupChats)
            .is_some(),
        "a failed fetch is shown, not asked again by itself"
    );
    assert!(
        !session
            .settings
            .scope_notification_settings
            .wants_fetch(&NotificationSettingsScope::GroupChats)
    );
    // Opening the page frees the scope for a retry.
    session.settings.scope_notification_settings.reopen();
    assert!(
        session
            .settings
            .scope_notification_settings
            .wants_fetch(&NotificationSettingsScope::GroupChats)
    );
    assert!(
        !session
            .settings
            .scope_notification_settings
            .contains_key(&NotificationSettingsScope::GroupChats)
    );
    // A later fetch for the same scope lands normally.
    let extra = session.request_for_scope(
        RequestPurpose::GetScopeNotificationSettings,
        NotificationSettingsScope::GroupChats,
    );
    session
        .settings
        .scope_notification_settings
        .begin(NotificationSettingsScope::GroupChats, extra);
    apply_json(
        &mut session,
        &seq,
        &sink,
        &scope_settings_json(&extra.0.to_string(), 0, true),
    );
    assert!(
        session
            .settings
            .scope_notification_settings
            .contains_key(&NotificationSettingsScope::GroupChats)
    );
    assert!(
        session
            .settings
            .scope_notification_settings
            .error(&NotificationSettingsScope::GroupChats)
            .is_none()
    );
}

#[test]
fn phase81_desktop_notification_replay() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    // Unmuted private chat, nothing read yet.
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNewChat","chat":{"id":7,"title":"Ada","type":{"@type":"chatTypePrivate","user_id":7},"unread_count":0}}"#,
    );
    // App in background: incoming unread message queues a notification.
    // Previews show by default, as in tdesktop.
    session.app_active = false;
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNewMessage","message":{"id":42,"chat_id":7,"is_outgoing":false,"content":{"@type":"messageText","text":{"@type":"formattedText","text":"hey you","entities":[]}}}}"#,
    );
    assert_eq!(session.settings.pending_notifications.len(), 1);
    let queued = &session.settings.pending_notifications[0];
    assert_eq!(queued.chat_id, ChatId(7));
    assert_eq!(queued.title, "Ada");
    assert_eq!(queued.count, 1);
    assert_eq!(queued.for_display().body, "hey you");
    session.settings.pending_notifications.clear();

    // Name only → generic body; text on again → the message preview.
    session.settings.notify_view = crate::notify::NotifyView::ShowName;
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNewMessage","message":{"id":60,"chat_id":7,"is_outgoing":false,"content":{"@type":"messageText","text":{"@type":"formattedText","text":"hey you","entities":[]}}}}"#,
    );
    assert_eq!(
        session.settings.pending_notifications[0].for_display().body,
        crate::notify::GENERIC_BODY
    );
    session.settings.pending_notifications.clear();
    session.settings.notify_view = crate::notify::NotifyView::ShowPreview;
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNewMessage","message":{"id":43,"chat_id":7,"is_outgoing":false,"content":{"@type":"messageText","text":{"@type":"formattedText","text":"hey you","entities":[]}}}}"#,
    );
    assert_eq!(session.settings.pending_notifications.len(), 1);
    assert_eq!(
        session.settings.pending_notifications[0].for_display().body,
        "hey you"
    );

    // Second message for the same chat coalesces into a burst summary.
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNewMessage","message":{"id":44,"chat_id":7,"is_outgoing":false,"content":{"@type":"messageText","text":{"@type":"formattedText","text":"and more","entities":[]}}}}"#,
    );
    assert_eq!(session.settings.pending_notifications.len(), 1);
    assert_eq!(session.settings.pending_notifications[0].count, 2);
    assert_eq!(
        session.settings.pending_notifications[0].for_display().body,
        "2 new messages"
    );
    session.settings.pending_notifications.clear();
}

#[test]
fn phase81_desktop_notification_suppressed_cases() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    // Muted chat.
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNewChat","chat":{"id":7,"title":"Ada","type":{"@type":"chatTypePrivate","user_id":7},"unread_count":0,"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":false,"mute_for":2147483647,"use_default_sound":true,"sound_id":"0","use_default_show_preview":true,"show_preview":true,"use_default_mute_stories":true,"mute_stories":false,"use_default_show_story_sound":true,"story_sound_id":"0","use_default_show_story_poster":true,"show_story_poster":false,"use_default_disable_pinned_message_notifications":true,"disable_pinned_message_notifications":false,"use_default_disable_mention_notifications":true,"disable_mention_notifications":false}}}"#,
    );
    // Unmuted chat.
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNewChat","chat":{"id":8,"title":"Noor","type":{"@type":"chatTypePrivate","user_id":8},"unread_count":0}}"#,
    );
    session.app_active = false;
    let incoming = |id: i64, chat_id: i64| {
        format!(
            r#"{{"@type":"updateNewMessage","message":{{"id":{id},"chat_id":{chat_id},"is_outgoing":false,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"hi","entities":[]}}}}}}}}"#
        )
    };
    // Muted → nothing.
    apply_json(&mut session, &seq, &sink, &incoming(1, 7));
    assert!(session.settings.pending_notifications.is_empty());
    // Outgoing → nothing.
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNewMessage","message":{"id":2,"chat_id":8,"is_outgoing":true,"content":{"@type":"messageText","text":{"@type":"formattedText","text":"hi","entities":[]}}}}"#,
    );
    assert!(session.settings.pending_notifications.is_empty());
    // Unknown chat → nothing.
    apply_json(&mut session, &seq, &sink, &incoming(3, 99));
    assert!(session.settings.pending_notifications.is_empty());
    // Currently open chat while the app is active → nothing.
    session.app_active = true;
    session.open_chat(ChatId(8));
    apply_json(&mut session, &seq, &sink, &incoming(4, 8));
    assert!(session.settings.pending_notifications.is_empty());
    // Same chat, app in background → notifies.
    session.app_active = false;
    apply_json(&mut session, &seq, &sink, &incoming(5, 8));
    assert_eq!(session.settings.pending_notifications.len(), 1);
    session.settings.pending_notifications.clear();
    // Already-read message (at/below the inbox read marker) → nothing.
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateChatReadInbox","chat_id":8,"last_read_inbox_message_id":6,"unread_count":0}"#,
    );
    apply_json(&mut session, &seq, &sink, &incoming(6, 8));
    assert!(session.settings.pending_notifications.is_empty());
}

#[test]
fn chat_action_choosing_sticker_label() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNewChat","chat":{"id":7,"title":"Alice","type":{"@type":"chatTypePrivate","user_id":7},"unread_count":0}}"#,
    );
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateChatAction","chat_id":7,"sender_id":{"@type":"messageSenderUser","user_id":7},"action":{"@type":"chatActionChoosingSticker"}}"#,
    );
    let chat = session.chats.get(&7).unwrap();
    assert!(!chat.is_peer_typing());
    assert_eq!(
        chat.peer_activity_label(),
        Some("choosing a sticker".into())
    );
    assert_eq!(chat.sidebar_preview(), "choosing a sticker");
    // A typing peer alongside wins over the sticker picker (tdesktop).
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateChatAction","chat_id":7,"sender_id":{"@type":"messageSenderUser","user_id":9},"action":{"@type":"chatActionTyping"}}"#,
    );
    assert_eq!(
        session.chats.get(&7).unwrap().peer_activity_label(),
        Some("typing".into())
    );
    // Cancel clears only the sticker sender; the typer remains.
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateChatAction","chat_id":7,"sender_id":{"@type":"messageSenderUser","user_id":7},"action":{"@type":"chatActionCancel"}}"#,
    );
    let chat = session.chats.get(&7).unwrap();
    assert_eq!(chat.peer_activity_label(), Some("typing".into()));
    assert_eq!(chat.sidebar_preview(), "typing");
}

#[test]
fn reset_all_notification_settings_keeps_the_scopes_its_updates_set() {
    // `resetAllNotificationSettings`: TDLib sends the reset scopes'
    // `updateScopeNotificationSettings` before its `ok`
    // (td/telegram/Requests.cpp resets, then `send_result`). The `ok` must
    // not wipe them, or Settings > Notifications stays on "Loading…".
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    session.settings.scope_notification_settings.insert(
        NotificationSettingsScope::GroupChats,
        ScopeNotificationSettings {
            mute_for: 2147483647,
            ..ScopeNotificationSettings::default()
        },
    );
    let extra = session.request(RequestPurpose::ResetAllNotificationSettings, None);
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateScopeNotificationSettings","scope":{"@type":"notificationSettingsScopeGroupChats"},"notification_settings":{"@type":"scopeNotificationSettings","mute_for":0,"sound_id":"0","show_preview":true,"use_default_mute_stories":true,"mute_stories":false,"story_sound_id":"0","show_story_poster":true,"disable_pinned_message_notifications":false,"disable_mention_notifications":false}}"#,
    );
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(r#"{{"@type":"ok","@extra":"{}"}}"#, extra.0),
    );
    let group = session
        .settings
        .scope_notification_settings
        .get(&NotificationSettingsScope::GroupChats)
        .map(|s| s.mute_for);
    assert_eq!(group, Some(0), "the reset value from the update stays");
}

#[test]
fn inapp_sounds_toggle_gates_notification_sound() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNewChat","chat":{"id":14,"title":"Demo group","type":{"@type":"chatTypeSupergroup","supergroup_id":14,"is_channel":false},"unread_count":0}}"#,
    );
    // Scope fetched with no mute and the default sound.
    let extra = session.request_for_scope(
        RequestPurpose::GetScopeNotificationSettings,
        NotificationSettingsScope::GroupChats,
    );
    session
        .settings
        .scope_notification_settings
        .begin(NotificationSettingsScope::GroupChats, extra);
    apply_json(
        &mut session,
        &seq,
        &sink,
        &scope_settings_json(&extra.0.to_string(), 0, true),
    );
    session.app_active = false;
    // Toggle on (default): existing behavior — the app default tone.
    let chat = session.chats.get(&14).unwrap();
    assert_eq!(
        session.notification_sound_for(chat),
        Some(notify::NotificationSoundKind::Default)
    );
    // Toggle off: no sound, regardless of mute/focus state.
    session.settings.inapp_sounds_enabled = false;
    let chat = session.chats.get(&14).unwrap();
    assert!(session.notification_sound_for(chat).is_none());
}

/// Parity slice: `chatNotificationSettings` JSON with every
/// `use_default_*` flag set — a "reset to default" payload.
fn default_chat_notification_settings_json() -> &'static str {
    r#"{"@type":"chatNotificationSettings","use_default_mute_for":true,"mute_for":0,"use_default_sound":true,"sound_id":"0","use_default_show_preview":true,"show_preview":false,"use_default_mute_stories":true,"mute_stories":false,"use_default_story_sound":true,"story_sound_id":"0","use_default_show_story_poster":true,"show_story_poster":false,"use_default_disable_pinned_message_notifications":true,"disable_pinned_message_notifications":false,"use_default_disable_mention_notifications":true,"disable_mention_notifications":false}"#
}

/// Parity slice: `getChatNotificationSettingsExceptions` answer lands
/// per scope (correlated via `pending.scope`) and clears the
/// in-flight mark.
#[test]
fn notification_exceptions_answer_lands_per_scope() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    let extra = session.request_for_scope(
        RequestPurpose::GetChatNotificationSettingsExceptions,
        NotificationSettingsScope::PrivateChats,
    );
    session
        .settings
        .notification_exceptions
        .entry(NotificationSettingsScope::PrivateChats)
        .or_default()
        .begin_with(extra);
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"chats","total_count":2,"chat_ids":[11,12],"@extra":"{}"}}"#,
            extra.0
        ),
    );
    assert_eq!(
        session.settings.notification_exceptions[&NotificationSettingsScope::PrivateChats],
        Fetch::Ready(vec![11, 12])
    );
}

/// A failed `getChatNotificationSettingsExceptions` leaves its loading
/// stage for a failure (shown with a Retry), never stuck on Loading.
#[test]
fn failed_notification_exceptions_fetch_retries() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    let extra = session.request_for_scope(
        RequestPurpose::GetChatNotificationSettingsExceptions,
        NotificationSettingsScope::GroupChats,
    );
    session
        .settings
        .notification_exceptions
        .entry(NotificationSettingsScope::GroupChats)
        .or_default()
        .begin_with(extra);
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"error","code":500,"message":"CANARY_EXC_ERR","@extra":"{}"}}"#,
            extra.0
        ),
    );
    let fetch = &session.settings.notification_exceptions[&NotificationSettingsScope::GroupChats];
    assert!(!fetch.is_loading());
    assert!(fetch.error().is_some());
}

/// Parity slice: `local_notification_exceptions` finds chats with any
/// non-default setting in the right scope (the screenshot demo's
/// answer path).
#[test]
fn local_notification_exceptions_scans_chats() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    // Private chat with a custom sound.
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNewChat","chat":{"id":7,"title":"m","type":{"@type":"chatTypePrivate","user_id":7},"unread_count":0,"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":true,"mute_for":0,"use_default_sound":false,"sound_id":"1","use_default_show_preview":true,"show_preview":false,"use_default_mute_stories":true,"mute_stories":false,"use_default_story_sound":true,"story_sound_id":"0","use_default_show_story_poster":true,"show_story_poster":false,"use_default_disable_pinned_message_notifications":true,"disable_pinned_message_notifications":false,"use_default_disable_mention_notifications":true,"disable_mention_notifications":false}}}"#,
    );
    // Group chat with fully default settings.
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNewChat","chat":{"id":14,"title":"g","type":{"@type":"chatTypeSupergroup","supergroup_id":14,"is_channel":false},"unread_count":0}}"#,
    );
    assert_eq!(
        session.local_notification_exceptions(NotificationSettingsScope::PrivateChats),
        vec![7]
    );
    assert!(
        session
            .local_notification_exceptions(NotificationSettingsScope::GroupChats)
            .is_empty()
    );
}

/// Parity slice: `updateChatNotificationSettings` keeps the cached
/// exceptions list honest — a reset to the scope default prunes just
/// the chat; any other change drops the scope's list so the next
/// dialog open refetches it.
#[test]
fn chat_notification_settings_update_refreshes_exceptions() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNewChat","chat":{"id":7,"title":"m","type":{"@type":"chatTypePrivate","user_id":7},"unread_count":0}}"#,
    );
    session.settings.notification_exceptions.insert(
        NotificationSettingsScope::PrivateChats,
        Fetch::Ready(vec![7, 9]),
    );
    // Reset to default prunes just the chat.
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"updateChatNotificationSettings","chat_id":7,"notification_settings":{}}}"#,
            default_chat_notification_settings_json()
        ),
    );
    assert_eq!(
        session.settings.notification_exceptions[&NotificationSettingsScope::PrivateChats],
        Fetch::Ready(vec![9])
    );
    // A custom change drops the whole cached list.
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateChatNotificationSettings","chat_id":7,"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":false,"mute_for":0,"use_default_sound":true,"sound_id":"0","use_default_show_preview":true,"show_preview":false,"use_default_mute_stories":true,"mute_stories":false,"use_default_story_sound":true,"story_sound_id":"0","use_default_show_story_poster":true,"show_story_poster":false,"use_default_disable_pinned_message_notifications":true,"disable_pinned_message_notifications":false,"use_default_disable_mention_notifications":true,"disable_mention_notifications":false}}"#,
    );
    assert!(
        !session
            .settings
            .notification_exceptions
            .contains_key(&NotificationSettingsScope::PrivateChats)
    );
}

#[test]
fn story_settings_effective_mute_and_poster_follow_scope_then_chat_exception() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    // Private chat keeping all story defaults.
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNewChat","chat":{"id":7,"title":"m","type":{"@type":"chatTypePrivate","user_id":7},"unread_count":0,"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":true,"mute_for":0,"use_default_sound":true,"sound_id":"0","use_default_show_preview":true,"show_preview":true,"use_default_mute_stories":true,"mute_stories":false,"use_default_story_sound":true,"story_sound_id":"0","use_default_show_story_poster":true,"show_story_poster":false,"use_default_disable_pinned_message_notifications":true,"disable_pinned_message_notifications":false,"use_default_disable_mention_notifications":true,"disable_mention_notifications":false}}}"#,
    );
    // Scope defaults: stories muted, poster shown — the chat's
    // `use_default_*` flags defer to these.
    session.settings.scope_notification_settings.insert(
        NotificationSettingsScope::PrivateChats,
        ScopeNotificationSettings {
            mute_stories: true,
            show_story_poster: true,
            ..Default::default()
        },
    );
    let chat = session.chats.get(&7).unwrap();
    assert!(session.effective_story_muted(chat));
    assert!(session.effective_story_poster(chat));
    // Per-chat exceptions override the scope defaults.
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateChatNotificationSettings","chat_id":7,"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":true,"mute_for":0,"use_default_sound":true,"sound_id":"0","use_default_show_preview":true,"show_preview":true,"use_default_mute_stories":false,"mute_stories":false,"use_default_story_sound":true,"story_sound_id":"0","use_default_show_story_poster":false,"show_story_poster":false,"use_default_disable_pinned_message_notifications":true,"disable_pinned_message_notifications":false,"use_default_disable_mention_notifications":true,"disable_mention_notifications":false}}"#,
    );
    let chat = session.chats.get(&7).unwrap();
    assert!(!session.effective_story_muted(chat));
    assert!(!session.effective_story_poster(chat));
}

#[test]
fn group_chat_actions_name_the_sender_by_first_name() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateUser","user":{"id":31,"first_name":"Ada","last_name":"Lovelace","type":{"@type":"userTypeRegular"}}}"#,
    );
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNewChat","chat":{"id":21,"title":"Club","type":{"@type":"chatTypeBasicGroup","basic_group_id":21},"unread_count":0}}"#,
    );
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateChatAction","chat_id":21,"sender_id":{"@type":"messageSenderUser","user_id":31},"action":{"@type":"chatActionRecordingVoiceNote"}}"#,
    );
    let chat = session.chats.get(&21).unwrap();
    assert_eq!(
        chat.peer_activity_label().as_deref(),
        Some("Ada is recording a voice message")
    );
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateChatAction","chat_id":21,"sender_id":{"@type":"messageSenderUser","user_id":31},"action":{"@type":"chatActionWatchingAnimations"}}"#,
    );
    assert_eq!(session.chats.get(&21).unwrap().peer_activity_label(), None);
}

const GROUP_CHAT: &str = r#"{"@type":"updateNewChat","chat":{"id":14,"title":"Crew","type":{"@type":"chatTypeSupergroup","supergroup_id":14,"is_channel":false},"unread_count":0}}"#;
const NEW_TEXT: &str = r#"{"@type":"updateNewMessage","message":{"id":42,"chat_id":14,"is_outgoing":false,"content":{"@type":"messageText","text":{"@type":"formattedText","text":"hey","entities":[]}}}}"#;
const READ_ALL: &str = r#"{"@type":"updateChatReadInbox","chat_id":14,"last_read_inbox_message_id":42,"unread_count":0}"#;

#[test]
fn reading_a_chat_withdraws_its_shown_notification() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    apply_json(&mut session, &seq, &sink, GROUP_CHAT);
    session.app_active = false;
    apply_json(&mut session, &seq, &sink, NEW_TEXT);
    assert_eq!(session.settings.pending_notifications.len(), 1);
    // The UI shows the toast and drains the queue.
    session.settings.pending_notifications.clear();
    apply_json(&mut session, &seq, &sink, READ_ALL);
    assert_eq!(session.settings.notified.clears_due(), vec![ChatId(14)]);
    // Nothing is cleared twice.
    session.settings.notified.take_clears();
    apply_json(&mut session, &seq, &sink, READ_ALL);
    assert!(session.settings.notified.clears_due().is_empty());
}

#[test]
fn reading_before_the_toast_is_shown_drops_the_queued_one() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    apply_json(&mut session, &seq, &sink, GROUP_CHAT);
    session.app_active = false;
    apply_json(&mut session, &seq, &sink, NEW_TEXT);
    apply_json(&mut session, &seq, &sink, READ_ALL);
    assert!(session.settings.pending_notifications.is_empty());
}

#[test]
fn a_partial_read_keeps_the_notification() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    apply_json(&mut session, &seq, &sink, GROUP_CHAT);
    session.app_active = false;
    apply_json(&mut session, &seq, &sink, NEW_TEXT);
    session.settings.pending_notifications.clear();
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateChatReadInbox","chat_id":14,"last_read_inbox_message_id":40,"unread_count":2}"#,
    );
    assert!(session.settings.notified.clears_due().is_empty());
}

#[test]
fn an_emptied_notification_group_withdraws_the_toast() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    apply_json(&mut session, &seq, &sink, GROUP_CHAT);
    session.app_active = false;
    apply_json(&mut session, &seq, &sink, NEW_TEXT);
    session.settings.pending_notifications.clear();
    // Still has notifications: nothing happens.
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNotificationGroup","notification_group_id":1,"type":{"@type":"notificationGroupTypeMessages"},"chat_id":14,"notification_settings_chat_id":14,"notification_sound_id":"0","total_count":1,"added_notifications":[],"removed_notification_ids":[5]}"#,
    );
    assert!(session.settings.notified.clears_due().is_empty());
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNotificationGroup","notification_group_id":1,"type":{"@type":"notificationGroupTypeMessages"},"chat_id":14,"notification_settings_chat_id":14,"notification_sound_id":"0","total_count":0,"added_notifications":[],"removed_notification_ids":[6]}"#,
    );
    assert_eq!(session.settings.notified.clears_due(), vec![ChatId(14)]);
}

#[test]
fn active_notifications_from_a_previous_launch_can_be_cleared() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    apply_json(&mut session, &seq, &sink, GROUP_CHAT);
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateActiveNotifications","groups":[{"@type":"notificationGroup","id":1,"type":{"@type":"notificationGroupTypeMessages"},"chat_id":14,"total_count":2,"notifications":[]},{"@type":"notificationGroup","id":2,"type":{"@type":"notificationGroupTypeMessages"},"chat_id":15,"total_count":0,"notifications":[]}]}"#,
    );
    assert!(session.settings.notified.is_shown(ChatId(14)));
    assert!(!session.settings.notified.is_shown(ChatId(15)));
    apply_json(&mut session, &seq, &sink, READ_ALL);
    assert_eq!(session.settings.notified.clears_due(), vec![ChatId(14)]);
}

const REACTION_SETTINGS_ALL: &str = r#"{"@type":"updateReactionNotificationSettings","notification_settings":{"@type":"reactionNotificationSettings","message_reaction_source":{"@type":"reactionNotificationSourceAll"},"story_reaction_source":{"@type":"reactionNotificationSourceNone"},"poll_vote_source":{"@type":"reactionNotificationSourceNone"},"sound_id":"-1","show_preview":true}}"#;
const REACTION_UPDATE: &str = r#"{"@type":"updateMessageUnreadReactions","chat_id":14,"message_id":7,"unread_reactions":[{"@type":"unreadReaction","type":{"@type":"reactionTypeEmoji","emoji":"❤"},"sender_id":{"@type":"messageSenderUser","user_id":31},"is_big":false}],"unread_reaction_count":COUNT}"#;
const OWN_MESSAGE: &str = r#"{"@type":"updateNewMessage","message":{"id":7,"chat_id":14,"is_outgoing":true,"content":{"@type":"messageText","text":{"@type":"formattedText","text":"See you","entities":[]}}}}"#;
const REACTOR: &str = r#"{"@type":"updateUser","user":{"id":31,"first_name":"Ada","last_name":"Lovelace","is_contact":false,"type":{"@type":"userTypeRegular"},"status":{"@type":"userStatusOffline","was_online":1}}}"#;

fn reaction_update(count: u32) -> String {
    REACTION_UPDATE.replace("COUNT", &count.to_string())
}

#[test]
fn a_new_reaction_notifies_when_the_setting_allows_it() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    apply_json(&mut session, &seq, &sink, GROUP_CHAT);
    apply_json(&mut session, &seq, &sink, REACTOR);
    apply_json(&mut session, &seq, &sink, OWN_MESSAGE);
    session.app_active = false;
    // The default source is "none": the reaction badge updates silently.
    apply_json(&mut session, &seq, &sink, &reaction_update(1));
    assert!(session.settings.pending_notifications.is_empty());
    assert_eq!(session.chats[&14].unread_reaction_count, 1);

    apply_json(&mut session, &seq, &sink, REACTION_SETTINGS_ALL);
    apply_json(&mut session, &seq, &sink, &reaction_update(2));
    let queued = &session.settings.pending_notifications;
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].title, "Crew");
    assert_eq!(queued[0].body, "Ada Lovelace: \u{2764} to your \"See you\"");
}

#[test]
fn reading_a_reaction_does_not_notify() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    apply_json(&mut session, &seq, &sink, GROUP_CHAT);
    session.app_active = false;
    apply_json(&mut session, &seq, &sink, REACTION_SETTINGS_ALL);
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateMessageUnreadReactions","chat_id":14,"message_id":7,"unread_reactions":[],"unread_reaction_count":0}"#,
    );
    assert!(session.settings.pending_notifications.is_empty());
}

#[test]
fn the_contacts_source_ignores_strangers() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    apply_json(&mut session, &seq, &sink, GROUP_CHAT);
    apply_json(&mut session, &seq, &sink, REACTOR);
    session.app_active = false;
    apply_json(
        &mut session,
        &seq,
        &sink,
        &REACTION_SETTINGS_ALL.replace(
            "reactionNotificationSourceAll",
            "reactionNotificationSourceContacts",
        ),
    );
    apply_json(&mut session, &seq, &sink, &reaction_update(1));
    assert!(session.settings.pending_notifications.is_empty());
}

#[test]
fn default_auto_delete_roundtrip_and_failure() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    let extra = session.request(RequestPurpose::GetDefaultAutoDelete, None);
    session.settings.default_auto_delete.begin_with(extra);
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"messageAutoDeleteTime","time":604800,"@extra":"{}"}}"#,
            extra.0
        ),
    );
    assert_eq!(
        session.settings.default_auto_delete.data().copied(),
        Some(604_800)
    );
    assert!(!session.settings.default_auto_delete.is_loading());

    let extra = session.request(
        RequestPurpose::Settings(SettingsPurpose::SetDefaultAutoDelete { seconds: 86_400 }),
        None,
    );
    session.settings.default_auto_delete.begin_with(extra);
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(r#"{{"@type":"ok","@extra":"{}"}}"#, extra.0),
    );
    assert_eq!(
        session.settings.default_auto_delete.data().copied(),
        Some(86_400)
    );

    let extra = session.request(
        RequestPurpose::Settings(SettingsPurpose::SetDefaultAutoDelete { seconds: 0 }),
        None,
    );
    session.settings.default_auto_delete.begin_with(extra);
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"error","code":400,"message":"nope","@extra":"{}"}}"#,
            extra.0
        ),
    );
    assert_eq!(
        session.settings.default_auto_delete.data().copied(),
        Some(86_400),
        "a refusal keeps the old value"
    );
    assert!(session.settings.default_auto_delete.error().is_some());
    assert!(!session.settings.default_auto_delete.is_loading());
}

#[test]
fn group_notification_names_the_sender() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    apply_json(&mut session, &seq, &sink, GROUP_CHAT);
    apply_json(&mut session, &seq, &sink, REACTOR);
    session.app_active = false;
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNewMessage","message":{"id":42,"chat_id":14,"sender_id":{"@type":"messageSenderUser","user_id":31},"is_outgoing":false,"content":{"@type":"messageText","text":{"@type":"formattedText","text":"lunch?","entities":[]}}}}"#,
    );
    let queued = &session.settings.pending_notifications;
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].title, "Crew");
    assert_eq!(queued[0].body, "Ada Lovelace: lunch?");
}

#[test]
fn effective_muted_covers_all_scopes_exceptions_timed_expiry_and_saved_messages() {
    use crate::telegram::envelope::MUTE_FOREVER;

    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);

    // Seed private user (101), bot (102), basic group (103), supergroup (104),
    // inheriting channel (105), and exception channel (106), plus Saved Messages (100).
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateOption","name":"my_id","value":{"@type":"optionValueInteger","value":"100"}}"#,
    );
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateUser","user":{"@type":"user","id":102,"first_name":"Helper","last_name":"Bot","type":{"@type":"userTypeBot"}}}"#,
    );
    let chats = [
        r#"{"@type":"updateNewChat","chat":{"id":100,"title":"Saved Messages","type":{"@type":"chatTypePrivate","user_id":100},"unread_count":0,"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":true,"mute_for":0}}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":101,"title":"Alice","type":{"@type":"chatTypePrivate","user_id":101},"unread_count":1,"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":true,"mute_for":0}}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":102,"title":"HelperBot","type":{"@type":"chatTypePrivate","user_id":102},"unread_count":2,"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":false,"mute_for":2147483647}}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":103,"title":"Small Group","type":{"@type":"chatTypeBasicGroup","basic_group_id":103},"unread_count":1,"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":true,"mute_for":0}}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":104,"title":"Big Supergroup","type":{"@type":"chatTypeSupergroup","supergroup_id":104,"is_channel":false},"unread_count":1,"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":true,"mute_for":0}}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":105,"title":"News Channel","type":{"@type":"chatTypeSupergroup","supergroup_id":105,"is_channel":true},"unread_count":1,"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":true,"mute_for":0}}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":106,"title":"Alert Channel","type":{"@type":"chatTypeSupergroup","supergroup_id":106,"is_channel":true},"unread_count":3,"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":false,"mute_for":0}}}"#,
    ];
    for json in chats {
        apply_json(&mut session, &seq, &sink, json);
    }

    // Scenario 4: inheriting unmuted scopes -> only explicitly muted bot (102) is muted.
    assert!(!session.effective_muted(session.chats.get(&100).unwrap()));
    assert!(!session.effective_muted(session.chats.get(&101).unwrap()));
    assert!(session.effective_muted(session.chats.get(&102).unwrap()));
    assert!(session.effective_muted_forever(session.chats.get(&102).unwrap()));
    assert!(!session.effective_muted(session.chats.get(&103).unwrap()));
    assert!(!session.effective_muted(session.chats.get(&104).unwrap()));
    assert!(!session.effective_muted(session.chats.get(&105).unwrap()));
    assert!(!session.effective_muted(session.chats.get(&106).unwrap()));

    // Scenario 2 & 3 & 5: runtime updateScopeNotificationSettings mutes ChannelChats forever.
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateScopeNotificationSettings","scope":{"@type":"notificationSettingsScopeChannelChats"},"notification_settings":{"@type":"scopeNotificationSettings","mute_for":2147483647,"sound_id":"0","show_preview":true,"use_default_mute_stories":true,"mute_stories":false,"story_sound_id":"0","show_story_poster":true,"disable_pinned_message_notifications":false,"disable_mention_notifications":false}}"#,
    );
    assert!(session.effective_muted(session.chats.get(&105).unwrap()));
    assert!(session.effective_muted_forever(session.chats.get(&105).unwrap()));
    assert!(!session.effective_muted(session.chats.get(&106).unwrap()));
    assert!(!session.effective_muted(session.chats.get(&101).unwrap()));

    // Mute PrivateChats (timed 1 hour) and GroupChats (forever).
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateScopeNotificationSettings","scope":{"@type":"notificationSettingsScopePrivateChats"},"notification_settings":{"@type":"scopeNotificationSettings","mute_for":3600,"sound_id":"0","show_preview":true,"use_default_mute_stories":true,"mute_stories":false,"story_sound_id":"0","show_story_poster":true,"disable_pinned_message_notifications":false,"disable_mention_notifications":false}}"#,
    );
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateScopeNotificationSettings","scope":{"@type":"notificationSettingsScopeGroupChats"},"notification_settings":{"@type":"scopeNotificationSettings","mute_for":2147483647,"sound_id":"0","show_preview":true,"use_default_mute_stories":true,"mute_stories":false,"story_sound_id":"0","show_story_poster":true,"disable_pinned_message_notifications":false,"disable_mention_notifications":false}}"#,
    );
    // Saved Messages stays unmuted even when PrivateChats scope is muted.
    assert!(!session.effective_muted(session.chats.get(&100).unwrap()));
    // Private chat (101) is timed-muted (not forever).
    assert!(session.effective_muted(session.chats.get(&101).unwrap()));
    assert!(!session.effective_muted_forever(session.chats.get(&101).unwrap()));
    // Basic group (103) and supergroup (104) inherit GroupChats mute forever.
    assert!(session.effective_muted(session.chats.get(&103).unwrap()));
    assert!(session.effective_muted_forever(session.chats.get(&103).unwrap()));
    assert!(session.effective_muted(session.chats.get(&104).unwrap()));
    assert!(session.effective_muted_forever(session.chats.get(&104).unwrap()));

    // Timed mute expiry via updateScopeNotificationSettings / updateChatNotificationSettings.
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateScopeNotificationSettings","scope":{"@type":"notificationSettingsScopePrivateChats"},"notification_settings":{"@type":"scopeNotificationSettings","mute_for":0,"sound_id":"0","show_preview":true,"use_default_mute_stories":true,"mute_stories":false,"story_sound_id":"0","show_story_poster":true,"disable_pinned_message_notifications":false,"disable_mention_notifications":false}}"#,
    );
    assert!(!session.effective_muted(session.chats.get(&101).unwrap()));
    // Explicitly muted bot (102) stays muted when PrivateChats scope unmutes.
    assert!(session.effective_muted(session.chats.get(&102).unwrap()));
    assert_eq!(
        session.effective_mute_for(session.chats.get(&102).unwrap()),
        MUTE_FOREVER
    );

    // Timed mute on chat 101 expires when mute_for becomes 0.
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateChatNotificationSettings","chat_id":101,"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":false,"mute_for":3600,"use_default_sound":true,"sound_id":"0","use_default_show_preview":true,"show_preview":true,"use_default_mute_stories":true,"mute_stories":false,"use_default_story_sound":true,"story_sound_id":"0","use_default_show_story_poster":true,"show_story_poster":true,"use_default_disable_pinned_message_notifications":true,"disable_pinned_message_notifications":false,"use_default_disable_mention_notifications":true,"disable_mention_notifications":false}}"#,
    );
    assert!(session.effective_muted(session.chats.get(&101).unwrap()));
    assert!(!session.effective_muted_forever(session.chats.get(&101).unwrap()));
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateChatNotificationSettings","chat_id":101,"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":false,"mute_for":0,"use_default_sound":true,"sound_id":"0","use_default_show_preview":true,"show_preview":true,"use_default_mute_stories":true,"mute_stories":false,"use_default_story_sound":true,"story_sound_id":"0","use_default_show_story_poster":true,"show_story_poster":true,"use_default_disable_pinned_message_notifications":true,"disable_pinned_message_notifications":false,"use_default_disable_mention_notifications":true,"disable_mention_notifications":false}}"#,
    );
    assert!(!session.effective_muted(session.chats.get(&101).unwrap()));
}

#[test]
fn effective_forum_topic_muted_forever_inherits_parent_and_scope() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);

    // Forum supergroup (200) inheriting GroupChats scope, with two topics:
    // topic 1 inherits parent/scope; topic 2 explicitly overrides to timed 1h.
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNewChat","chat":{"id":200,"title":"Forum","type":{"@type":"chatTypeSupergroup","supergroup_id":200,"is_channel":false},"unread_count":0,"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":true,"mute_for":0}}}"#,
    );
    let extra = session.ask_forum_topics(ChatId(200));
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"forumTopics","@extra":"{}","total_count":2,"topics":[{{"info":{{"@type":"forumTopicInfo","chat_id":200,"forum_topic_id":1,"name":"General","icon":{{"@type":"forumTopicIcon","color":0,"custom_emoji_id":"0"}},"is_general":true,"is_closed":false,"is_hidden":false}},"order":"2","is_pinned":false,"unread_count":0,"last_read_inbox_message_id":0,"notification_settings":{{"@type":"chatNotificationSettings","use_default_mute_for":true,"mute_for":0}}}},{{"info":{{"@type":"forumTopicInfo","chat_id":200,"forum_topic_id":2,"name":"Timed","icon":{{"@type":"forumTopicIcon","color":0,"custom_emoji_id":"0"}},"is_general":false,"is_closed":false,"is_hidden":false}},"order":"1","is_pinned":false,"unread_count":0,"last_read_inbox_message_id":0,"notification_settings":{{"@type":"chatNotificationSettings","use_default_mute_for":false,"mute_for":3600}}}}],"next_offset_date":0,"next_offset_message_id":0,"next_offset_forum_topic_id":0}}"#,
            extra.0
        ),
    );

    // GroupChats scope muted forever -> topic 1 is muted forever; topic 2 is timed-muted.
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateScopeNotificationSettings","scope":{"@type":"notificationSettingsScopeGroupChats"},"notification_settings":{"@type":"scopeNotificationSettings","mute_for":2147483647,"sound_id":"0","show_preview":true,"use_default_mute_stories":true,"mute_stories":false,"story_sound_id":"0","show_story_poster":true,"disable_pinned_message_notifications":false,"disable_mention_notifications":false}}"#,
    );
    let topic1 = session.threads.forum_topics.topic(200, 1).unwrap();
    let topic2 = session.threads.forum_topics.topic(200, 2).unwrap();
    assert!(session.effective_forum_topic_muted(ChatId(200), topic1));
    assert!(session.effective_forum_topic_muted_forever(ChatId(200), topic1));
    assert!(session.topic_is_muted(ChatId(200), topic1));
    assert!(session.effective_forum_topic_muted(ChatId(200), topic2));
    assert!(!session.effective_forum_topic_muted_forever(ChatId(200), topic2));

    // Unmuting GroupChats scope clears topic 1; muting parent chat 200 forever restores it.
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateScopeNotificationSettings","scope":{"@type":"notificationSettingsScopeGroupChats"},"notification_settings":{"@type":"scopeNotificationSettings","mute_for":0,"sound_id":"0","show_preview":true,"use_default_mute_stories":true,"mute_stories":false,"story_sound_id":"0","show_story_poster":true,"disable_pinned_message_notifications":false,"disable_mention_notifications":false}}"#,
    );
    let topic1 = session.threads.forum_topics.topic(200, 1).unwrap();
    assert!(!session.effective_forum_topic_muted(ChatId(200), topic1));
    assert!(!session.effective_forum_topic_muted_forever(ChatId(200), topic1));

    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateChatNotificationSettings","chat_id":200,"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":false,"mute_for":2147483647,"use_default_sound":true,"sound_id":"0","use_default_show_preview":true,"show_preview":true,"use_default_mute_stories":true,"mute_stories":false,"use_default_story_sound":true,"story_sound_id":"0","use_default_show_story_poster":true,"show_story_poster":true,"use_default_disable_pinned_message_notifications":true,"disable_pinned_message_notifications":false,"use_default_disable_mention_notifications":true,"disable_mention_notifications":false}}"#,
    );
    let topic1 = session.threads.forum_topics.topic(200, 1).unwrap();
    assert!(session.effective_forum_topic_muted(ChatId(200), topic1));
    assert!(session.effective_forum_topic_muted_forever(ChatId(200), topic1));
}

/// Telegram Desktop `skipSentNotification` keeps the time of the
/// notification it showed: a toggle every 50 minutes notifies again after
/// the hour.
#[test]
fn the_hour_runs_from_the_notification_shown() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    for json in [GROUP_CHAT, REACTOR, OWN_MESSAGE, REACTION_SETTINGS_ALL] {
        apply_json(&mut session, &seq, &sink, json);
    }
    session.app_active = false;
    let reaction = crate::telegram::envelope::UnreadReaction {
        reaction_type: crate::telegram::envelope::ReactionType::emoji("\u{2764}"),
        sender: Some(crate::telegram::envelope::MessageSender::User { user_id: 31 }),
    };
    let start = crate::clock::Instant::now();
    let mut shown = Vec::new();
    for minutes in [0, 50, 100, 150] {
        let now = start + std::time::Duration::from_secs(minutes * 60);
        session.queue_reaction_notification(ChatId(14), MessageId(7), &reaction, now);
        if !session.settings.pending_notifications.is_empty() {
            shown.push(minutes);
            session.settings.pending_notifications.clear();
        }
    }
    assert_eq!(shown, [0, 100]);
}
