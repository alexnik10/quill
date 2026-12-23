use super::*;

#[test]
fn startup_reveal_waits_then_decides() {
    assert_eq!(tray_startup_reveal(true, false, 0), Some(false));
    assert_eq!(tray_startup_reveal(false, true, 0), None);
    assert_eq!(tray_startup_reveal(false, true, 1499), None);
    assert_eq!(tray_startup_reveal(false, true, 1500), Some(true));
    assert_eq!(tray_startup_reveal(false, false, 10), Some(true));
}
#[test]
fn the_notification_toggles_are_left_out_while_locked() {
    assert_eq!(
        TrayToggles::for_session(None, false),
        TrayToggles::Shown {
            notifications: true,
            sounds: true
        }
    );
    assert_eq!(TrayToggles::for_session(None, true), TrayToggles::Hidden);
}

#[test]
fn tray_menu_routes_only_its_own_actions() {
    assert_eq!(menu_action("quill-tray-open"), Some(TrayAction::Open));
    assert_eq!(menu_action("quill-tray-quit"), Some(TrayAction::Quit));
    assert_eq!(menu_action("quill-tray-lock"), Some(TrayAction::Lock));
    assert_eq!(
        menu_action("quill-tray-notifications"),
        Some(TrayAction::ToggleNotifications)
    );
    assert_eq!(
        menu_action("quill-tray-sounds"),
        Some(TrayAction::ToggleSounds)
    );
    assert_eq!(menu_action("quit"), None);
    assert_eq!(menu_action(""), None);
}

/// The toggles say what a click does: "Disable" while on, "Enable" while
/// off, each on its own; locked, they are left out and the rest stays.
#[test]
fn tray_menu_words_follow_the_toggles() {
    crate::lang::isolate_thread();
    let texts = TrayMenuTexts::new(TrayToggles::Shown {
        notifications: true,
        sounds: false,
    });
    assert_eq!(texts.open, "Open Quill");
    assert_eq!(texts.quit, "Quit Quill");
    assert_eq!(
        texts.toggles,
        Some(menu::ToggleTexts {
            notifications: "Disable notifications",
            sounds: "Enable notification sounds",
        })
    );
    let flipped = TrayMenuTexts::new(TrayToggles::Shown {
        notifications: false,
        sounds: true,
    });
    assert_eq!(
        flipped.toggles,
        Some(menu::ToggleTexts {
            notifications: "Enable notifications",
            sounds: "Disable notification sounds",
        })
    );
    let locked = TrayMenuTexts::new(TrayToggles::Hidden);
    assert_eq!(locked.toggles, None);
    assert_eq!((locked.open, locked.quit), (texts.open, texts.quit));
}

/// Windows out of the box: the close button hides to the tray while the
/// icon is up, and quits once the user turns the icon off or picks "Quit".
#[test]
fn a_new_windows_install_closes_to_the_tray() {
    use CloseOutcome::*;
    use WindowAway::Hide as H;
    use close_behavior::CloseBehavior;
    let background = CloseBehavior::platform_default(true).runs_in_background();
    assert_eq!(close_outcome(background, true, false, H, true), Away(H));
    assert_eq!(close_outcome(background, true, false, H, false), Away(H));
    assert_eq!(close_outcome(background, false, false, H, true), Quit);
    let quit = CloseBehavior::Quit.runs_in_background();
    assert_eq!(close_outcome(quit, true, false, H, true), Quit);
    // Linux keeps quitting by default.
    let linux = CloseBehavior::platform_default(false).runs_in_background();
    assert_eq!(close_outcome(linux, true, false, H, true), Quit);
}
use crate::diagnostics::MemorySink;
use crate::ids::{AccountKey, ChatId, MessageId};
use crate::settings::BadgePrefs;
use crate::state::{ChatSummary, ListUnreadTotals, Session, UnreadPair};
use crate::telegram::envelope::{ChatKind, ChatNotificationSettings};
use std::collections::BTreeMap;
use std::sync::Arc;

fn chat(id: i64, unread_count: i32) -> ChatSummary {
    ChatSummary {
        id: ChatId(id),
        title: format!("chat {id}"),
        kind: ChatKind::Unknown,
        unread_count,
        last_read_inbox_message_id: MessageId(0),
        last_read_outbox_message_id: MessageId(0),
        main: None,
        archive: None,
        folder_positions: BTreeMap::new(),
        notification_settings: ChatNotificationSettings::default(),
        last: None,
        sender_actions: Vec::new(),
        draft: None,
        my_member: Default::default(),
        is_forum: None,
        photo_file_id: None,
        permissions: None,
        can_be_deleted_for_all_users: false,
        can_be_deleted_only_for_self: false,
        is_marked_as_unread: false,
        is_marked_as_spam: false,
        unread_mention_count: 0,
        unread_reaction_count: 0,
        unread_poll_vote_count: 0,
        can_be_reported: false,
        blocked: false,
        secret_state: None,
        message_auto_delete_time: 0,
        video_chat: None,
    }
}

fn session_with(counts: &[i32]) -> Session {
    let mut session = Session::new(AccountKey("tray-test".into()), Arc::new(MemorySink::new()));
    for (i, &unread_count) in counts.iter().enumerate() {
        session.chats.insert(i as i64, chat(i as i64, unread_count));
    }
    session
}

fn muted_chat(id: i64, unread_count: i32) -> ChatSummary {
    let mut c = chat(id, unread_count);
    c.notification_settings = c.notification_settings.with_mute_for(i32::MAX);
    c
}

fn archived_chat(id: i64, unread_count: i32) -> ChatSummary {
    let mut c = chat(id, unread_count);
    c.archive.get_or_insert_with(Default::default);
    c
}

#[test]
fn badge_count_sums_and_ignores_negative() {
    let session = session_with(&[3, 0, 7, -5]);
    assert_eq!(badge_count(&session, &BadgePrefs::default()), 10);
}

#[test]
fn badge_count_includes_muted_chats_by_default() {
    // Muted chats count: Telegram Desktop's badge includes them by
    // default (`_includeMutedCounter = true`).
    let mut session = Session::new(
        AccountKey("tray-test-muted".into()),
        Arc::new(MemorySink::new()),
    );
    session.chats.insert(0, chat(0, 5));
    session.chats.insert(1, muted_chat(1, 9));
    assert_eq!(badge_count(&session, &BadgePrefs::default()), 14);
}

#[test]
fn badge_count_excludes_muted_when_opted_out() {
    let mut session = Session::new(
        AccountKey("tray-test-no-muted".into()),
        Arc::new(MemorySink::new()),
    );
    session.chats.insert(0, chat(0, 5));
    session.chats.insert(1, muted_chat(1, 9));
    let prefs = BadgePrefs {
        include_muted: false,
        ..BadgePrefs::default()
    };
    assert_eq!(badge_count(&session, &prefs), 5);
}

#[test]
fn badge_count_includes_archived_chats_by_default() {
    // tdesktop folds the all-muted archive into the main list, so it
    // counts while muted chats do.
    let mut session = Session::new(
        AccountKey("tray-test-archived".into()),
        Arc::new(MemorySink::new()),
    );
    session.chats.insert(0, chat(0, 5));
    session.chats.insert(1, archived_chat(1, 9));
    assert_eq!(badge_count(&session, &BadgePrefs::default()), 14);
}

#[test]
fn badge_count_excludes_archived_when_opted_out_or_muted_excluded() {
    let mut session = Session::new(
        AccountKey("tray-test-archived-out".into()),
        Arc::new(MemorySink::new()),
    );
    session.chats.insert(0, chat(0, 5));
    session.chats.insert(1, archived_chat(1, 9));
    let no_archive = BadgePrefs {
        include_archived: false,
        ..BadgePrefs::default()
    };
    assert_eq!(badge_count(&session, &no_archive), 5);
    let no_muted = BadgePrefs {
        include_muted: false,
        ..BadgePrefs::default()
    };
    assert_eq!(badge_count(&session, &no_muted), 5);
}

#[test]
fn badge_count_marked_as_unread_counts_one_in_fallback() {
    let mut session = session_with(&[0, 2]);
    session.chats.get_mut(&0).unwrap().is_marked_as_unread = true;
    assert_eq!(badge_count(&session, &BadgePrefs::default()), 3);
    let prefs = BadgePrefs {
        count_messages: false,
        ..BadgePrefs::default()
    };
    assert_eq!(badge_count(&session, &prefs), 2);
}

fn with_totals(session: &mut Session) {
    // Loaded chats are a small slice; the server totals are what count.
    session.chats.insert(0, chat(0, 1));
    session.chat_list.unread_totals.main = ListUnreadTotals {
        messages: Some(UnreadPair {
            all: 44,
            unmuted: 13,
        }),
        chats: Some(UnreadPair {
            all: 20,
            unmuted: 6,
        }),
    };
    session.chat_list.unread_totals.archive = ListUnreadTotals {
        messages: Some(UnreadPair {
            all: 30,
            unmuted: 0,
        }),
        chats: Some(UnreadPair { all: 9, unmuted: 0 }),
    };
}

#[test]
fn badge_count_uses_server_totals_over_loaded_chats() {
    let mut session = Session::new(AccountKey("t-totals".into()), Arc::new(MemorySink::new()));
    with_totals(&mut session);
    // Default: messages, muted + archive (all-muted) included.
    assert_eq!(badge_count(&session, &BadgePrefs::default()), 44 + 30);
    let chats = BadgePrefs {
        count_messages: false,
        ..BadgePrefs::default()
    };
    assert_eq!(badge_count(&session, &chats), 20 + 9);
    let unmuted = BadgePrefs {
        include_muted: false,
        ..BadgePrefs::default()
    };
    assert_eq!(badge_count(&session, &unmuted), 13);
    let no_archive = BadgePrefs {
        include_archived: false,
        ..BadgePrefs::default()
    };
    assert_eq!(badge_count(&session, &no_archive), 44);
}

#[test]
fn badge_count_totals_fall_back_per_list() {
    // Only the main totals arrived: the archive sums its loaded chats.
    let mut session = Session::new(AccountKey("t-partial".into()), Arc::new(MemorySink::new()));
    session.chats.insert(1, archived_chat(1, 4));
    session.chat_list.unread_totals.main.messages = Some(UnreadPair {
        all: 10,
        unmuted: 7,
    });
    assert_eq!(badge_count(&session, &BadgePrefs::default()), 14);
}

#[test]
fn badge_count_can_count_chats_instead_of_messages() {
    let session = session_with(&[3, 0, 7, -5]);
    let prefs = BadgePrefs {
        count_messages: false,
        ..BadgePrefs::default()
    };
    assert_eq!(badge_count(&session, &prefs), 2);
}

#[test]
fn badge_count_saturates() {
    let session = session_with(&[i32::MAX, i32::MAX, i32::MAX]);
    assert_eq!(badge_count(&session, &BadgePrefs::default()), u32::MAX);
}

#[test]
fn icon_is_64x64_rgba() {
    let (rgba, w, h) = render_tray_icon(7);
    assert_eq!((w, h), (ICON_SIZE, ICON_SIZE));
    assert_eq!(rgba.len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
}

fn red_pixel_count(rgba: &[u8]) -> usize {
    let (chunks, _) = rgba.as_chunks::<4>();
    chunks
        .iter()
        .filter(|px| px[0] == 0xFF && px[1] == 0x3B && px[2] == 0x30)
        .count()
}

#[test]
fn badge_red_only_when_unread() {
    let (rgba, _, _) = render_tray_icon(5);
    assert!(red_pixel_count(&rgba) > 100);
    let (rgba, _, _) = render_tray_icon(0);
    assert_eq!(red_pixel_count(&rgba), 0);
}

#[test]
fn template_is_black_with_alpha_and_cuts_digits_out() {
    let (plain, _, _) = render_tray_template(0);
    let (chunks, _) = plain.as_chunks::<4>();
    assert!(chunks.iter().all(|p| p[0] == 0 && p[1] == 0 && p[2] == 0));
    assert!(chunks.iter().any(|p| p[3] == 0xFF), "glyph is drawn");
    let (badged, _, _) = render_tray_template(7);
    assert_ne!(plain, badged);
    let (chunks, _) = badged.as_chunks::<4>();
    assert!(chunks.iter().all(|p| p[0] == 0 && p[1] == 0 && p[2] == 0));
}

#[test]
fn badge_caps_at_99_plus() {
    // Renders without panic; the capped badge differs from the 99 badge.
    let (a, _, _) = render_tray_icon(99);
    let (b, _, _) = render_tray_icon(150);
    assert_ne!(a, b);
    assert!(red_pixel_count(&b) > 100);
}

#[test]
fn tooltip_names_the_unread_count() {
    assert_eq!(tray_tooltip(0), "Quill");
    assert_eq!(tray_tooltip(3), "Quill \u{2014} 3 unread");
}

#[test]
fn argb32_pixmap_is_network_byte_order() {
    assert_eq!(
        rgba_to_argb32(&[0x11, 0x22, 0x33, 0x44, 0xAA, 0xBB, 0xCC, 0xDD]),
        vec![0x44, 0x11, 0x22, 0x33, 0xDD, 0xAA, 0xBB, 0xCC]
    );
    let (rgba, w, h) = render_tray_icon(0);
    assert_eq!(rgba_to_argb32(&rgba).len(), (w * h * 4) as usize);
}

#[test]
fn overlay_icon_is_empty_without_unread_and_centered_pill_with_unread() {
    let (empty, w, h) = render_overlay_icon(0);
    assert_eq!((w, h), (ICON_SIZE, ICON_SIZE));
    assert!(empty.as_chunks::<4>().0.iter().all(|p| p[3] == 0));

    let (rgba, _, _) = render_overlay_icon(7);
    let red = |p: &[u8; 4]| *p == BADGE_RED;
    assert!(rgba.as_chunks::<4>().0.iter().any(red));
    // The pill is vertically centered: no opaque pixel in the top or
    // bottom margin rows.
    let margin = ((ICON_SIZE - BADGE_HEIGHT) / 2) as usize;
    let row = (ICON_SIZE * 4) as usize;
    assert!(
        rgba[..margin * row]
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[3] == 0)
    );
    assert!(
        rgba[(ICON_SIZE as usize - margin) * row..]
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[3] == 0)
    );
    // The top-right badge of the tray icon starts at row 0, so the
    // overlay differs from it.
    assert_ne!(rgba, render_tray_icon(7).0);
}

#[test]
fn tray_switches_hide_without_a_tray() {
    // No tray host and the icon wanted: nothing to configure.
    assert_eq!(
        tray_setting_switches(false, true),
        TraySettingSwitches {
            show_tray_icon: false,
            start_in_tray: false,
            run_in_background: false
        }
    );
    // A live tray offers everything, on every OS.
    assert_eq!(
        tray_setting_switches(true, true),
        TraySettingSwitches {
            show_tray_icon: true,
            start_in_tray: true,
            run_in_background: true
        }
    );
    // The user turned the icon off: only the way back stays visible.
    assert_eq!(
        tray_setting_switches(false, false),
        TraySettingSwitches {
            show_tray_icon: true,
            start_in_tray: false,
            run_in_background: false
        }
    );
}

#[test]
fn closing_runs_in_the_background_only_with_a_tray() {
    use CloseOutcome::*;
    use WindowAway::{Hide as H, Minimize as M};
    assert_eq!(close_outcome(false, true, false, H, true), Quit);
    assert_eq!(close_outcome(true, false, false, H, true), Quit);
    assert_eq!(close_outcome(true, true, false, H, false), Away(H));
    assert_eq!(close_outcome(true, true, true, H, false), Away(H));
    assert_eq!(close_outcome(true, true, false, M, true), Away(M));
}

/// Wayland (issue #1576): a window that cannot hide is parked, never left
/// to a minimize the compositor may ignore, and "quit" still quits.
#[test]
fn closing_in_the_background_on_wayland_parks_the_window() {
    use CloseOutcome::*;
    use WindowAway::Park;
    assert_eq!(close_outcome(true, true, false, Park, true), Away(Park));
    assert_eq!(close_outcome(true, true, false, Park, false), Away(Park));
    assert_eq!(close_outcome(false, true, false, Park, true), Quit);
    assert_eq!(close_outcome(true, false, false, Park, true), Quit);
}

#[test]
fn a_mac_hides_while_an_account_is_signed_in_and_quits_without_one() {
    use CloseOutcome::*;
    use WindowAway::Hide as H;
    // Default settings: "Run in the background" off.
    assert_eq!(close_outcome(false, true, true, H, true), Away(H));
    assert_eq!(close_outcome(false, false, true, H, true), Away(H));
    assert_eq!(close_outcome(false, true, true, H, false), Quit);
    assert_eq!(close_outcome(true, false, true, H, false), Quit);
}

#[test]
fn minimize_hides_the_main_window_only_on_a_mac_running_in_the_background() {
    assert!(minimize_hides_main_window(true, true, true));
    assert!(!minimize_hides_main_window(false, true, true));
    assert!(!minimize_hides_main_window(true, false, true));
    assert!(!minimize_hides_main_window(true, true, false));
}

#[test]
fn badge_cache_follows_revision_and_prefs() {
    use super::badge_cache::BadgeCache;
    let mut session = session_with(&[3, 4]);
    let prefs = BadgePrefs::default();
    let mut cache = BadgeCache::default();
    assert_eq!(cache.get(&session, &prefs), 7);
    // Same revision: the memo answers without recounting.
    if let Some(chat) = session.chats.get_mut(&0) {
        chat.unread_count = 10;
    }
    assert_eq!(cache.get(&session, &prefs), 7);
    // A change to what the badge counts: recounted.
    session.touch_unread();
    assert_eq!(cache.get(&session, &prefs), 14);
    // Preferences are part of the key.
    let no_messages = BadgePrefs {
        count_messages: false,
        ..prefs
    };
    assert_eq!(cache.get(&session, &no_messages), 2);
}

/// Reading a forum topic locally shows on the cached badge at once, before
/// the server's `updateForumTopic` confirms it.
#[test]
fn badge_cache_sees_a_topic_read_locally() {
    use super::badge_cache::BadgeCache;
    let mut session = session_with(&[]);
    let mut forum = chat(1, 0);
    forum.is_forum = Some(true);
    session.chats.insert(1, forum);
    session
        .threads
        .forum_topics
        .insert(1, vec![topic(1, 3), topic(2, 4)]);
    let prefs = BadgePrefs::default();
    let mut cache = BadgeCache::default();
    assert_eq!(cache.get(&session, &prefs), 7);
    session.mark_forum_topic_read_locally(crate::ids::ChatId(1), 2);
    assert_eq!(cache.get(&session, &prefs), 3);
}

/// The demo's folder "Mark as read" shows on the cached badge at once.
#[test]
fn badge_cache_sees_a_folder_read_locally() {
    use super::badge_cache::BadgeCache;
    let mut session = session_with(&[]);
    let mut in_folder = chat(1, 3);
    in_folder.folder_positions.insert(5, 1);
    session.chats.insert(1, in_folder);
    session.chats.insert(2, chat(2, 4));
    let prefs = BadgePrefs::default();
    let mut cache = BadgeCache::default();
    assert_eq!(cache.get(&session, &prefs), 7);
    session.mark_chats_read_locally(|chat| chat.folder_positions.contains_key(&5));
    assert_eq!(cache.get(&session, &prefs), 4);
}

fn topic(id: i32, unread_count: i32) -> crate::telegram::envelope::ForumTopic {
    crate::telegram::envelope::ForumTopic {
        forum_topic_id: id,
        name: format!("topic {id}"),
        is_general: false,
        is_closed: false,
        is_pinned: false,
        is_hidden: false,
        unread_count,
        order: i64::from(id),
        last_message_preview: String::new(),
        last_message: None,
        icon_color: 0,
        icon_custom_emoji_id: 0,
        last_message_id: 100,
        last_read_inbox_message_id: 50,
        notification_settings: ChatNotificationSettings::default(),
        unread_mention_count: 0,
        unread_reaction_count: 0,
        unread_poll_vote_count: 0,
        creation_date: 0,
        creator: None,
        is_outgoing: false,
        draft: None,
    }
}

/// A forum's topics count on top of the list, minus what the chat itself
/// counts; muted and archived forums follow the same rules as chats, and
/// topics of a chat that is no forum count nothing.
#[test]
fn badge_count_adds_forum_topics() {
    let mut session = session_with(&[]);
    let forum = |mut chat: ChatSummary| {
        chat.is_forum = Some(true);
        chat
    };
    session.chats.insert(1, forum(chat(1, 2)));
    session.chats.insert(2, forum(muted_chat(2, 0)));
    session.chats.insert(3, forum(archived_chat(3, 0)));
    session.chats.insert(4, chat(4, 0));
    session.chats.insert(5, chat(5, 3));
    let topics = &mut session.threads.forum_topics;
    topics.insert(1, vec![topic(1, 3), topic(2, 4)]);
    topics.insert(2, vec![topic(1, 5)]);
    topics.insert(3, vec![topic(1, 1)]);
    topics.insert(4, vec![topic(1, 9)]);
    let prefs = BadgePrefs::default();
    assert_eq!(badge_count(&session, &prefs), 16);
    let unmuted = BadgePrefs {
        include_muted: false,
        ..prefs
    };
    assert_eq!(badge_count(&session, &unmuted), 10);
    let chats = BadgePrefs {
        count_messages: false,
        ..prefs
    };
    assert_eq!(badge_count(&session, &chats), 4);
    with_totals(&mut session);
    assert_eq!(badge_count(&session, &prefs), 44 + 30 + 11);
}

/// A forum the user left drops out of every list, but its loaded topics
/// stay: they count in no badge.
#[test]
fn badge_count_skips_topics_of_a_forum_the_user_left() {
    let mut session = session_with(&[]);
    let mut left = chat(1, 0);
    left.is_forum = Some(true);
    left.assume_member_status(Some(crate::telegram::envelope::ChannelMemberStatus::Left));
    session.chats.insert(1, left);
    session.threads.forum_topics.insert(1, vec![topic(1, 3)]);
    assert_eq!(badge_count(&session, &BadgePrefs::default()), 0);
    with_totals(&mut session);
    assert_eq!(badge_count(&session, &BadgePrefs::default()), 44 + 30);
}

#[cfg(all(feature = "ui", any(windows, target_os = "macos")))]
#[test]
fn a_left_click_on_the_icon_opens_quill_and_other_clicks_do_not() {
    use tray_icon::{MouseButton, MouseButtonState, Rect, TrayIconEvent, TrayIconId};
    let position = tray_icon::dpi::PhysicalPosition::new(0.0, 0.0);
    let click = |button, button_state| TrayIconEvent::Click {
        id: TrayIconId::new("quill"),
        position,
        rect: Rect::default(),
        button,
        button_state,
    };
    assert!(icon_click_opens(&click(
        MouseButton::Left,
        MouseButtonState::Up
    )));
    assert!(!icon_click_opens(&click(
        MouseButton::Left,
        MouseButtonState::Down
    )));
    assert!(!icon_click_opens(&click(
        MouseButton::Right,
        MouseButtonState::Up
    )));
    assert!(!icon_click_opens(&click(
        MouseButton::Middle,
        MouseButtonState::Up
    )));
}
