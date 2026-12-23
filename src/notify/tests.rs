use super::*;
use crate::telegram::envelope::{MessageContent, TextContent};

fn test_message(chat_id: i64, id: i64, outgoing: bool, text: &str) -> ParsedMessage {
    ParsedMessage {
        sender: None,
        id: MessageId(id),
        chat_id: ChatId(chat_id),
        date: 0,
        is_outgoing: outgoing,
        is_pinned: false,
        media_album_id: 0,
        author_signature: None,
        ephemeral: None,
        content: MessageContent::Text(TextContent::plain(text)),
        files: Vec::new(),
        reply_to: None,
        forward_info: None,
        extras: Default::default(),
        interaction_info: None,
        reply_markup: None,
        self_destruct: None,
        auto_delete: None,
        scheduling_state: None,
        send_state: Default::default(),
    }
}

fn input<'a>(
    message: &'a ParsedMessage,
    app_active: bool,
    open_chat: Option<ChatId>,
) -> NotifyInput<'a> {
    NotifyInput {
        message,
        chat_title: Some("Ada"),
        chat_muted: false,
        last_read_inbox_message_id: Some(MessageId(0)),
        open_chat,
        app_active,
        shown_in_active_window: false,
        view: NotifyView::default(),
        sender_name: None,
        pinned_allowed: true,
        contact_joined_allowed: true,
    }
}

#[test]
fn background_incoming_message_notifies_with_preview() {
    let message = test_message(7, 42, false, "hello there");
    let notification = decide_notify(&input(&message, false, None)).expect("notify");
    assert_eq!(notification.chat_id, ChatId(7));
    assert_eq!(notification.title, "Ada");
    assert_eq!(notification.body, "hello there");
}

#[test]
fn foreground_other_chat_still_notifies() {
    // "or the chat isn't open": app active but a different chat is open.
    let message = test_message(7, 42, false, "hello");
    let notification = decide_notify(&input(&message, true, Some(ChatId(9)))).expect("notify");
    assert_eq!(notification.title, "Ada");
}

#[test]
fn background_open_chat_still_notifies() {
    // The chat is "open" server-side but the user isn't looking at the app.
    let message = test_message(7, 42, false, "hello");
    let notification = decide_notify(&input(&message, false, Some(ChatId(7)))).expect("notify");
    assert_eq!(notification.title, "Ada");
}

#[test]
fn foreground_open_chat_does_not_notify() {
    let message = test_message(7, 42, false, "hello");
    assert!(decide_notify(&input(&message, true, Some(ChatId(7)))).is_none());
}

#[test]
fn outgoing_message_does_not_notify() {
    let message = test_message(7, 42, true, "hello");
    assert!(decide_notify(&input(&message, false, None)).is_none());
}

#[test]
fn muted_chat_does_not_notify() {
    let message = test_message(7, 42, false, "hello");
    let mut ctx = input(&message, false, None);
    ctx.chat_muted = true;
    assert!(decide_notify(&ctx).is_none());
}

#[test]
fn already_read_message_does_not_notify() {
    let message = test_message(7, 42, false, "hello");
    let mut ctx = input(&message, false, None);
    ctx.last_read_inbox_message_id = Some(MessageId(42));
    assert!(decide_notify(&ctx).is_none());
    // Strictly newer than the read marker still notifies.
    let newer = test_message(7, 43, false, "hello");
    let mut ctx = input(&newer, false, None);
    ctx.last_read_inbox_message_id = Some(MessageId(42));
    assert!(decide_notify(&ctx).is_some());
}

#[test]
fn unknown_chat_does_not_notify() {
    let message = test_message(7, 42, false, "hello");
    let mut ctx = input(&message, false, None);
    ctx.chat_title = None;
    assert!(decide_notify(&ctx).is_none());
}

#[test]
fn default_view_shows_name_and_text() {
    // Regression: previews were hidden by default with no way to turn
    // them on, so every toast read "New message".
    assert_eq!(NotifyView::default(), NotifyView::ShowPreview);
    let message = test_message(7, 42, false, "secret text");
    let notification = decide_notify(&input(&message, false, None)).expect("notify");
    assert_eq!(notification.body, "secret text");
}

#[test]
fn name_only_view_shows_generic_body() {
    let message = test_message(7, 42, false, "secret text");
    let mut ctx = input(&message, false, None);
    ctx.view = NotifyView::ShowName;
    let notification = decide_notify(&ctx).expect("notify");
    assert_eq!(notification.title, "Ada");
    assert_eq!(notification.body, GENERIC_BODY);
}

#[test]
fn nothing_view_hides_chat_and_text() {
    let message = test_message(7, 42, false, "secret text");
    let mut ctx = input(&message, false, None);
    ctx.view = NotifyView::ShowNothing;
    ctx.sender_name = Some("Grace");
    let notification = decide_notify(&ctx).expect("notify");
    assert_eq!(notification.title, APP_TITLE);
    assert_eq!(notification.body, GENERIC_BODY);
}

#[test]
fn group_sender_prefixes_the_text() {
    let message = test_message(7, 42, false, "lunch?");
    let mut ctx = input(&message, false, None);
    ctx.sender_name = Some("Grace");
    let notification = decide_notify(&ctx).expect("notify");
    assert_eq!(notification.body, "Grace: lunch?");
}

#[test]
fn view_switches_follow_tdesktop() {
    assert_eq!(
        NotifyView::from_switches(true, true),
        NotifyView::ShowPreview
    );
    assert_eq!(NotifyView::from_switches(true, false), NotifyView::ShowName);
    assert_eq!(
        NotifyView::from_switches(false, false),
        NotifyView::ShowNothing
    );
    // Text implies name.
    assert_eq!(
        NotifyView::from_switches(false, true),
        NotifyView::ShowPreview
    );
    // Name off takes the text with it; text on brings the name back.
    assert_eq!(
        NotifyView::ShowPreview.toggled(true, false),
        NotifyView::ShowNothing
    );
    assert_eq!(
        NotifyView::ShowNothing.toggled(false, true),
        NotifyView::ShowPreview
    );
    assert_eq!(
        NotifyView::ShowPreview.toggled(false, false),
        NotifyView::ShowName
    );
    assert_eq!(
        NotifyView::ShowNothing.toggled(true, true),
        NotifyView::ShowName
    );
}

#[test]
fn old_prefs_with_hidden_previews_load_showing_previews() {
    let json = r#"{"version":1,"account":"primary","hide_notification_previews":true,"inapp_sounds_enabled":true}"#;
    let prefs: crate::settings::Preferences = serde_json::from_str(json).expect("prefs");
    assert_eq!(prefs.notify_view, NotifyView::ShowPreview);
}

#[test]
fn empty_preview_falls_back_to_generic_body() {
    let message = test_message(7, 42, false, "   ");
    let notification = decide_notify(&input(&message, false, None)).expect("notify");
    assert_eq!(notification.body, GENERIC_BODY);
}

#[test]
fn bursts_in_two_forum_topics_stay_two_entries() {
    let in_topic = |topic: Option<i32>, id: i64| OsNotification {
        chat_id: ChatId(7),
        message_id: Some(MessageId(id)),
        reacted_message: None,
        topic_id: topic,
        title: "Forum".into(),
        body: format!("m{id}"),
    };
    let mut queue = Vec::new();
    coalesce_notification(&mut queue, in_topic(Some(1), 10));
    coalesce_notification(&mut queue, in_topic(Some(2), 20));
    coalesce_notification(&mut queue, in_topic(Some(1), 11));
    assert_eq!(queue.len(), 2);
    assert_eq!(queue[0].count, 2);
    assert_eq!(queue[0].message_id, Some(MessageId(11)));
    assert_eq!(queue[1].message_id, Some(MessageId(20)));
}

#[test]
fn locked_notifications_reveal_no_sender_or_text() {
    let mut queue = Vec::new();
    coalesce_notification(
        &mut queue,
        OsNotification {
            chat_id: ChatId(7),
            message_id: None,
            reacted_message: None,
            topic_id: None,
            title: "Ada".into(),
            body: "my secret".into(),
        },
    );
    let shown = queue[0].for_locked_display();
    assert_eq!(shown.chat_id, ChatId(7));
    assert!(!shown.title.contains("Ada") && !shown.body.contains("secret"));
    coalesce_notification(
        &mut queue,
        OsNotification {
            chat_id: ChatId(7),
            message_id: None,
            reacted_message: None,
            topic_id: None,
            title: "Ada".into(),
            body: "more".into(),
        },
    );
    assert_eq!(queue[0].for_locked_display().body, "2 new messages");
}

#[test]
fn coalesce_bursts_into_summary() {
    let mut queue = Vec::new();
    let first = OsNotification {
        chat_id: ChatId(7),
        message_id: None,
        reacted_message: None,
        topic_id: None,
        title: "Ada".into(),
        body: "one".into(),
    };
    coalesce_notification(&mut queue, first);
    coalesce_notification(
        &mut queue,
        OsNotification {
            chat_id: ChatId(7),
            message_id: None,
            reacted_message: None,
            topic_id: None,
            title: "Ada".into(),
            body: "two".into(),
        },
    );
    coalesce_notification(
        &mut queue,
        OsNotification {
            chat_id: ChatId(8),
            message_id: None,
            reacted_message: None,
            topic_id: None,
            title: "Noor".into(),
            body: "hi".into(),
        },
    );
    assert_eq!(queue.len(), 2);
    assert_eq!(queue[0].count, 2);
    assert_eq!(queue[0].for_display().body, "2 new messages");
    assert_eq!(queue[0].for_display().title, "Ada");
    assert_eq!(queue[1].count, 1);
    assert_eq!(queue[1].for_display().body, "hi");
}

#[test]
fn linux_command_shape() {
    let notification = OsNotification {
        chat_id: ChatId(7),
        message_id: None,
        reacted_message: None,
        topic_id: None,
        title: "Ada".into(),
        body: "hello".into(),
    };
    let cmd = linux_notify_send_command(&notification, None, false);
    assert_eq!(cmd.program, "notify-send");
    assert_eq!(
        cmd.args,
        vec![
            "--app-name=Quill",
            "--wait",
            "--action=default=Open",
            "--action=reply=Reply",
            "--action=read=Mark as read",
            "--",
            "Ada",
            "hello",
        ]
    );
    assert!(cmd.report_click);
}

#[test]
fn notification_tag_roundtrips() {
    let tag = notification_tag("primary", ChatId(-1001234));
    assert_eq!(tag, "account:primary:chat:-1001234");
    assert_eq!(
        parse_notification_tag(&tag),
        Some(("account:primary", ChatId(-1001234)))
    );
    assert_eq!(parse_notification_tag("account:x:chat:nope"), None);
    assert_eq!(parse_notification_tag("no-chat-here"), None);
}

#[test]
fn aumid_key_is_under_classes_appusermodelid() {
    assert_eq!(
        aumid_registry_key("org.shinycake.quill"),
        r"Software\Classes\AppUserModelId\org.shinycake.quill"
    );
}

#[test]
fn native_backend_spawns_no_command() {
    let notification = OsNotification {
        chat_id: ChatId(7),
        message_id: None,
        reacted_message: None,
        topic_id: None,
        title: "Ada".into(),
        body: "hello".into(),
    };
    let native = cfg!(any(target_os = "macos", target_os = "windows"));
    assert_eq!(current_backend() == NotifyBackend::Native, native);
    if native {
        assert!(build_notification_command(&notification).is_none());
    }
}

#[test]
fn linux_command_passes_the_avatar_icon_before_the_separator() {
    let notification = OsNotification {
        chat_id: ChatId(7),
        message_id: None,
        reacted_message: None,
        topic_id: None,
        title: "Ann".to_string(),
        body: "hi".to_string(),
    };
    let icon = std::path::Path::new("/cache/a.png");
    let with = linux_notify_send_command(&notification, Some(icon), false);
    let sep = with.args.iter().position(|a| a == "--").unwrap();
    let at = with
        .args
        .iter()
        .position(|a| a == "--icon=/cache/a.png")
        .unwrap();
    assert!(at < sep);
    let without = linux_notify_send_command(&notification, None, false);
    assert!(!without.args.iter().any(|a| a.starts_with("--icon")));
}

#[test]
fn failed_spawn_never_clicks() {
    let cmd = NotificationCommand {
        program: "quill-definitely-not-a-real-binary".to_string(),
        args: Vec::new(),
        report_click: true,
    };
    assert!(matches!(
        run_notification_command(&cmd),
        NotificationOutcome::Dismissed
    ));
}

fn sound_input(app_active: bool) -> SoundInput {
    SoundInput {
        app_active,
        chat_muted: false,
        use_default_sound: true,
        chat_sound_id: 0,
        scope_sound_id: None,
    }
}

#[test]
fn focused_window_never_plays_sound() {
    assert!(decide_notification_sound(&sound_input(true)).is_none());
}

#[test]
fn muted_chat_never_plays_sound() {
    let mut input = sound_input(false);
    input.chat_muted = true;
    assert!(decide_notification_sound(&input).is_none());
}

#[test]
fn unknown_scope_plays_default_tone() {
    // `use_default_sound` with scope settings not yet fetched → app default.
    assert_eq!(
        decide_notification_sound(&sound_input(false)),
        Some(NotificationSoundKind::Default)
    );
}

#[test]
fn disabled_chat_sound_is_silent() {
    // Explicit exception sound 0 = disabled (schema line 3350).
    let mut input = sound_input(false);
    input.use_default_sound = false;
    input.chat_sound_id = 0;
    assert!(decide_notification_sound(&input).is_none());
}

#[test]
fn custom_chat_sound_resolves() {
    let mut input = sound_input(false);
    input.use_default_sound = false;
    input.chat_sound_id = 99;
    assert_eq!(
        decide_notification_sound(&input),
        Some(NotificationSoundKind::Custom(99))
    );
}

#[test]
fn scope_sound_minus_one_is_default_tone() {
    // `-1` = app-dependent default (schema line 3368).
    let mut input = sound_input(false);
    input.scope_sound_id = Some(-1);
    assert_eq!(
        decide_notification_sound(&input),
        Some(NotificationSoundKind::Default)
    );
}

#[test]
fn scope_sound_zero_is_silent() {
    let mut input = sound_input(false);
    input.scope_sound_id = Some(0);
    assert!(decide_notification_sound(&input).is_none());
}

#[test]
fn scope_custom_sound_resolves() {
    let mut input = sound_input(false);
    input.scope_sound_id = Some(42);
    assert_eq!(
        decide_notification_sound(&input),
        Some(NotificationSoundKind::Custom(42))
    );
}

#[test]
fn action_ids_roundtrip() {
    for action in NotificationAction::BUTTONS {
        assert_eq!(NotificationAction::from_id(Some(action.id())), action);
    }
    assert_eq!(NotificationAction::from_id(None), NotificationAction::Open);
    assert_eq!(
        NotificationAction::from_id(Some("default")),
        NotificationAction::Open
    );
    assert_eq!(
        NotificationAction::from_id(Some("garbage")),
        NotificationAction::Open
    );
    assert_eq!(NotificationAction::MarkRead.label(), "Mark as read");
}

#[test]
fn locked_apps_offer_no_buttons() {
    let chat = OsNotification {
        chat_id: ChatId(7),
        message_id: None,
        reacted_message: None,
        topic_id: None,
        title: "Ada".into(),
        body: "hello".into(),
    };
    assert!(action_buttons(&chat, true).is_empty());
    assert_eq!(
        action_buttons(&chat, false),
        vec![("reply", "Reply"), ("read", "Mark as read")]
    );
    let locked = linux_notify_send_command(&chat, None, true).args;
    assert!(
        !locked.iter().any(|arg| arg.contains("reply")),
        "{locked:?}"
    );
}

#[test]
fn a_notice_about_the_app_offers_no_reply_or_mark_as_read() {
    let notice = OsNotification::about_app("Disk is full".into(), "Free up space".into());
    assert!(action_buttons(&notice, false).is_empty());
    let args = linux_notify_send_command(&notice, None, false).args;
    assert_eq!(
        args,
        vec![
            "--app-name=Quill",
            "--wait",
            "--action=default=Open",
            "--",
            "Disk is full",
            "Free up space",
        ]
    );
}

#[test]
fn notify_send_output_picks_the_action() {
    assert_eq!(
        parse_notify_send_output("reply\n"),
        Some(NotificationAction::Reply)
    );
    assert_eq!(
        parse_notify_send_output("read"),
        Some(NotificationAction::MarkRead)
    );
    assert_eq!(
        parse_notify_send_output("default\n"),
        Some(NotificationAction::Open)
    );
    assert_eq!(parse_notify_send_output(""), None);
    assert_eq!(parse_notify_send_output("closed"), None);
}

fn reaction_input<'a>(source: ReactionNotificationSource) -> ReactionNotifyInput<'a> {
    ReactionNotifyInput {
        chat_id: ChatId(7),
        message_id: MessageId(5),
        chat_title: "Ada",
        source,
        sender_name: Some("Grace"),
        sender_is_contact: true,
        phrase: "\u{2764} to your message",
        show_preview: true,
        chat_muted: false,
        app_active: false,
        open_chat: None,
        shown_in_active_window: false,
    }
}

#[test]
fn reaction_source_gates_the_notification() {
    assert!(decide_reaction_notify(&reaction_input(ReactionNotificationSource::None)).is_none());
    let all = decide_reaction_notify(&reaction_input(ReactionNotificationSource::All)).unwrap();
    assert_eq!(all.title, "Ada");
    assert_eq!(all.body, "Grace: \u{2764} to your message");
    assert_eq!(all.reacted_message, Some(MessageId(5)));
    let mut stranger = reaction_input(ReactionNotificationSource::Contacts);
    stranger.sender_is_contact = false;
    assert!(decide_reaction_notify(&stranger).is_none());
    stranger.sender_is_contact = true;
    assert!(decide_reaction_notify(&stranger).is_some());
}

#[test]
fn reaction_respects_mute_focus_and_preview() {
    let mut muted = reaction_input(ReactionNotificationSource::All);
    muted.chat_muted = true;
    assert!(decide_reaction_notify(&muted).is_none());
    let mut open = reaction_input(ReactionNotificationSource::All);
    open.app_active = true;
    open.open_chat = Some(ChatId(7));
    assert!(decide_reaction_notify(&open).is_none());
    // The chat shown in the active chat window, whatever the main window has.
    let mut in_window = reaction_input(ReactionNotificationSource::All);
    in_window.app_active = true;
    in_window.shown_in_active_window = true;
    assert!(decide_reaction_notify(&in_window).is_none());
    let mut hidden = reaction_input(ReactionNotificationSource::All);
    hidden.show_preview = false;
    assert_eq!(
        decide_reaction_notify(&hidden).unwrap().body,
        "New reaction to your message"
    );
    let mut custom = reaction_input(ReactionNotificationSource::All);
    custom.phrase = "";
    assert_eq!(
        decide_reaction_notify(&custom).unwrap().body,
        "New reaction to your message"
    );
}

fn service_message(action: crate::telegram::envelope::ServiceAction) -> ParsedMessage {
    let mut message = test_message(7, 100, false, "");
    message.content = MessageContent::Action(Box::new(action));
    message
}

#[test]
fn pinned_message_follows_the_events_setting() {
    let message = service_message(crate::telegram::envelope::ServiceAction::Pin { message_id: 5 });
    assert!(decide_notify(&input(&message, false, None)).is_some());
    let mut ctx = input(&message, false, None);
    ctx.pinned_allowed = false;
    assert!(decide_notify(&ctx).is_none());
}

#[test]
fn contact_joined_follows_the_events_setting() {
    let message = service_message(crate::telegram::envelope::ServiceAction::ContactRegistered);
    assert!(decide_notify(&input(&message, false, None)).is_some());
    let mut ctx = input(&message, false, None);
    ctx.contact_joined_allowed = false;
    assert!(decide_notify(&ctx).is_none());
}

#[test]
fn event_switches_do_not_gate_ordinary_messages() {
    let message = test_message(7, 100, false, "hello");
    let mut ctx = input(&message, false, None);
    ctx.pinned_allowed = false;
    ctx.contact_joined_allowed = false;
    assert!(decide_notify(&ctx).is_some());
    assert_eq!(notify_event(&message.content), None);
}

#[test]
fn notification_carries_the_message_id_and_bursts_keep_the_newest() {
    let first = test_message(7, 42, false, "one");
    let notification = decide_notify(&input(&first, false, None)).expect("notify");
    assert_eq!(notification.message_id, Some(MessageId(42)));
    let mut queue = Vec::new();
    coalesce_notification(&mut queue, notification);
    let second = test_message(7, 43, false, "two");
    coalesce_notification(
        &mut queue,
        decide_notify(&input(&second, false, None)).expect("notify"),
    );
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].message_id, Some(MessageId(43)));
    assert_eq!(queue[0].for_display().message_id, Some(MessageId(43)));
    assert_eq!(
        queue[0].for_locked_display().message_id,
        Some(MessageId(43))
    );
}

#[test]
fn reaction_notifications_have_no_message_to_answer() {
    let reaction =
        decide_reaction_notify(&reaction_input(ReactionNotificationSource::All)).unwrap();
    assert_eq!(reaction.message_id, None);
}

#[test]
fn inline_reply_answers_the_message_in_groups_only() {
    let group = plan_inline_reply("  on my way ", false, false, Some(MessageId(42))).unwrap();
    assert_eq!(group.text, "on my way");
    assert_eq!(group.reply_to, Some(MessageId(42)));
    let private = plan_inline_reply("hi", false, true, Some(MessageId(42))).unwrap();
    assert_eq!(private.reply_to, None);
    let unknown = plan_inline_reply("hi", false, false, None).unwrap();
    assert_eq!(unknown.reply_to, None);
}

#[test]
fn inline_reply_sends_nothing_when_blank_or_locked() {
    assert_eq!(
        plan_inline_reply("   ", false, false, Some(MessageId(1))),
        None
    );
    assert_eq!(plan_inline_reply("", false, true, None), None);
    assert_eq!(
        plan_inline_reply("hello", true, false, Some(MessageId(1))),
        None
    );
}

fn photo_message(sizes: &[(&str, i32, i32)], secret: bool, spoiler: bool) -> ParsedMessage {
    use crate::telegram::envelope::{PhotoContent, PhotoSizeView};
    let mut message = test_message(7, 42, false, "");
    message.content = MessageContent::Photo(PhotoContent {
        caption: String::new(),
        caption_entities: Vec::new(),
        show_caption_above_media: false,
        sizes: sizes
            .iter()
            .zip(1..)
            .map(|(&(type_name, width, height), id)| PhotoSizeView {
                type_name: type_name.to_string(),
                width,
                height,
                file_id: FileId(id),
            })
            .collect(),
        is_secret: secret,
        has_spoiler: spoiler,
        has_stickers: false,
        minithumbnail: None,
    });
    message
}

const SIZES: [(&str, i32, i32); 4] = [
    ("m", 320, 240),
    ("x", 800, 600),
    ("y", 1280, 960),
    ("w", 2560, 1920),
];

#[test]
fn a_photo_notification_shows_the_800px_size() {
    let message = photo_message(&SIZES, false, false);
    assert_eq!(
        preview_photo(&message, NotifyView::ShowPreview, true, false),
        Some(FileId(2))
    );
    // Without an "x" size, the thumbnail; never the original.
    let small = photo_message(&[("m", 320, 240), ("w", 2560, 1920)], false, false);
    assert_eq!(
        preview_photo(&small, NotifyView::ShowPreview, true, false),
        Some(FileId(1))
    );
}

#[test]
fn photo_previews_follow_the_switch_and_the_text_view() {
    let message = photo_message(&SIZES, false, false);
    assert_eq!(
        preview_photo(&message, NotifyView::ShowPreview, false, false),
        None
    );
    assert_eq!(
        preview_photo(&message, NotifyView::ShowName, true, false),
        None
    );
    assert_eq!(
        preview_photo(&message, NotifyView::ShowNothing, true, false),
        None
    );
}

#[test]
fn private_photos_never_show_in_a_notification() {
    let spoiler = photo_message(&SIZES, false, true);
    let secret = photo_message(&SIZES, true, false);
    let normal = photo_message(&SIZES, false, false);
    assert_eq!(
        preview_photo(&spoiler, NotifyView::ShowPreview, true, false),
        None
    );
    assert_eq!(
        preview_photo(&secret, NotifyView::ShowPreview, true, false),
        None
    );
    // Nothing from a secret chat.
    assert_eq!(
        preview_photo(&normal, NotifyView::ShowPreview, true, true),
        None
    );
    // Text messages have no photo.
    let text = test_message(7, 43, false, "hi");
    assert_eq!(
        preview_photo(&text, NotifyView::ShowPreview, true, false),
        None
    );
}

#[test]
fn a_burst_keeps_its_first_photo() {
    let mut queue = Vec::new();
    let notification = |body: &str| OsNotification {
        chat_id: ChatId(7),
        message_id: None,
        reacted_message: None,
        topic_id: None,
        title: "Ada".into(),
        body: body.into(),
    };
    coalesce_notification_with_sound(&mut queue, notification("text"), None, None);
    coalesce_notification_with_sound(&mut queue, notification("photo"), None, Some(FileId(5)));
    coalesce_notification_with_sound(&mut queue, notification("photo"), None, Some(FileId(6)));
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].photo, Some(FileId(5)));
}

#[test]
fn a_zalgo_name_and_tags_are_not_drawn_in_a_notification() {
    let shown = OsNotification {
        chat_id: ChatId(7),
        message_id: None,
        reacted_message: None,
        topic_id: None,
        title: format!("Ada{}", "\u{0301}".repeat(40)),
        body: "hi \u{1F4DA}\u{E0069}\u{E007F} there".into(),
    }
    .shown();
    assert_eq!(shown.title, "Ada\u{0301}\u{0301}");
    assert_eq!(shown.body, "hi \u{1F4DA} there");
}
