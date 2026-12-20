//! The settings window in the UI (needs the `demo-capture` feature for
//! gpui-kit's test support): it covers the chats, pages switch from the
//! sidebar, boxes open over it, Esc steps back, Log out (on the Account
//! page) asks first, and a narrow window shows the list and a page in turn.

use super::SubPage;
use crate::ui::app::QuillApp;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::{DialogKind, QuillShell};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, px, size};
use quill::ids::ChatId;
use quill::settings_catalog::Page;

fn new_app(
    cx: &mut TestAppContext,
    width: f32,
) -> (Entity<QuillApp>, Entity<QuillShell>, VisualTestContext) {
    new_app_sized(cx, width, 800.)
}

fn new_app_sized(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
) -> (Entity<QuillApp>, Entity<QuillShell>, VisualTestContext) {
    let root = quill::scratch::process_dir("quill-settings-window");
    let _ = std::fs::create_dir_all(&root);
    quill::settings::use_isolated_app_root(root);
    cx.update(gpui_kit::init);
    cx.update(crate::ui::bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(width), px(height)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named("ready-chats")))
        });
        let shell = cx.new(|_| QuillShell::new(view.clone()));
        *slot_in.borrow_mut() = Some((view, shell.clone()));
        Root::new(shell, window, cx)
    });
    let (app, shell) = slot.borrow().clone().expect("app view");
    let vcx = VisualTestContext::from_window(handle.into(), cx);
    (app, shell, vcx)
}

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..2 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

fn shown(vcx: &mut VisualTestContext, selector: &'static str) -> bool {
    vcx.debug_bounds(selector).is_some()
}

fn open_dialog(shell: &Entity<QuillShell>, vcx: &mut VisualTestContext) -> Option<DialogKind> {
    vcx.run_until_parked();
    vcx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    vcx.update(|window, cx| window.render_frame(cx));
    shell.read_with(vcx, |shell, _| shell.open_dialog.kind())
}

#[gpui_kit::test]
fn settings_cover_the_chats_and_esc_brings_them_back(cx: &mut TestAppContext) {
    let (app, _, mut vcx) = new_app(cx, 1100.);
    let vcx = &mut vcx;
    frames(vcx);
    assert!(!shown(vcx, "settings-window"));
    app.update(vcx, |app, cx| {
        app.open_settings(None, cx);
        cx.notify();
    });
    frames(vcx);
    assert!(shown(vcx, "settings-window"));
    // A wide window shows Account until a page is chosen.
    assert!(shown(vcx, "settings-page-account"));
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    app.read_with(vcx, |app, _| assert!(!app.settings.open()));
    assert!(!shown(vcx, "settings-window"));
}

#[gpui_kit::test]
fn pages_switch_and_esc_leaves_a_subpage_first(cx: &mut TestAppContext) {
    let (app, _, mut vcx) = new_app(cx, 1100.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.open_settings(None, cx);
        cx.notify();
    });
    frames(vcx);
    app.update(vcx, |app, cx| app.show_settings_page(Page::Privacy, cx));
    frames(vcx);
    assert!(shown(vcx, "settings-page-privacy"));
    app.update(vcx, |app, cx| {
        app.show_settings_sub(SubPage::AskQuestion, cx)
    });
    frames(vcx);
    assert!(shown(vcx, "settings-page-about"));
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert!(app.settings.open());
        assert_eq!(app.settings.page(), Some(Page::About));
        assert_eq!(app.settings.sub(), None);
    });
}

#[gpui_kit::test]
fn a_box_opens_over_settings_and_closing_it_comes_back(cx: &mut TestAppContext) {
    let (app, shell, mut vcx) = new_app(cx, 1100.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.open_settings(Some(Page::Account), cx);
        cx.notify();
    });
    frames(vcx);
    vcx.update(|window, cx| window.click("settings-row-Accounts", cx));
    assert_eq!(open_dialog(&shell, vcx), Some(DialogKind::Accounts));
    app.update(vcx, |app, cx| {
        app.account.accounts.dialog = crate::ui::accounts::AccountsDialog::Closed;
        cx.notify();
    });
    assert_eq!(open_dialog(&shell, vcx), None);
    app.read_with(vcx, |app, _| assert!(app.settings.open()));
    assert!(shown(vcx, "settings-page-account"));
}

#[gpui_kit::test]
fn log_out_asks_before_signing_out(cx: &mut TestAppContext) {
    let (app, shell, mut vcx) = new_app_sized(cx, 1100., 1600.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.demo_settings(Page::Account, cx);
        cx.notify();
    });
    frames(vcx);
    vcx.update(|window, cx| window.click("settings-row-log-out", cx));
    assert_eq!(open_dialog(&shell, vcx), Some(DialogKind::LogOut));
    vcx.update(|window, cx| window.click("log-out-cancel", cx));
    assert_eq!(open_dialog(&shell, vcx), None);
    app.read_with(vcx, |app, _| {
        assert!(app.settings.open());
        assert!(
            !app.settings
                .box_open(crate::ui::settings_state::SettingsBox::LogOut)
        );
    });
}

#[gpui_kit::test]
fn opening_a_chat_closes_settings(cx: &mut TestAppContext) {
    let (app, _, mut vcx) = new_app(cx, 1100.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.open_settings(Some(Page::Calls), cx);
        cx.notify();
    });
    frames(vcx);
    let chat = app.read_with(vcx, |app, _| {
        app.session()
            .and_then(|s| s.chats.keys().min().copied())
            .map(ChatId)
            .expect("a demo chat")
    });
    app.update_in(vcx, |app, window, cx| {
        app.select_listed_chat(chat, window, cx)
    });
    frames(vcx);
    app.read_with(vcx, |app, _| assert!(!app.settings.open()));
    assert!(!shown(vcx, "settings-window"));
}

#[gpui_kit::test]
fn a_narrow_window_shows_the_list_then_a_page_with_a_way_back(cx: &mut TestAppContext) {
    let (app, _, mut vcx) = new_app(cx, 600.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.open_settings(None, cx);
        cx.notify();
    });
    frames(vcx);
    assert!(shown(vcx, "settings-sidebar"));
    assert!(!shown(vcx, "settings-page-account"));
    app.update(vcx, |app, cx| app.show_settings_page(Page::Calls, cx));
    frames(vcx);
    assert!(!shown(vcx, "settings-sidebar"));
    assert!(shown(vcx, "settings-page-calls"));
    vcx.update(|window, cx| window.click("settings-page-back", cx));
    frames(vcx);
    assert!(shown(vcx, "settings-sidebar"));
    app.read_with(vcx, |app, _| {
        assert!(app.settings.open());
        assert_eq!(app.settings.page(), None);
    });
}

fn query(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> String {
    app.read_with(vcx, |app, cx| app.settings.search.query(cx))
}

#[gpui_kit::test]
fn typing_searches_and_enter_opens_the_best_match(cx: &mut TestAppContext) {
    let (app, _, mut vcx) = new_app(cx, 1100.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.open_settings(None, cx);
        cx.notify();
    });
    frames(vcx);
    vcx.update(|window, cx| {
        let focus = app.read(cx).settings.focus.clone();
        window.focus(&focus, cx);
    });
    vcx.simulate_keystrokes("p");
    vcx.simulate_input("roxy");
    frames(vcx);
    assert_eq!(query(&app, vcx), "proxy");
    assert!(shown(vcx, "settings-search-results"));
    assert!(!shown(vcx, "settings-page-account"));
    vcx.simulate_keystrokes("enter");
    frames(vcx);
    assert_eq!(query(&app, vcx), "");
    assert!(shown(vcx, "settings-page-connection"));
    app.read_with(vcx, |app, _| {
        let recent = app.settings.search.recent_ids();
        assert!(
            recent
                .first()
                .is_some_and(|id| id.starts_with("connection")),
            "{recent:?}"
        );
    });
}

#[gpui_kit::test]
fn esc_clears_the_search_before_leaving_settings(cx: &mut TestAppContext) {
    let (app, _, mut vcx) = new_app(cx, 1100.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.open_settings(Some(Page::Calls), cx);
        cx.notify();
    });
    frames(vcx);
    vcx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-f"
    } else {
        "ctrl-f"
    });
    vcx.simulate_input("notif");
    frames(vcx);
    assert!(shown(vcx, "settings-search-results"));
    vcx.simulate_keystrokes("down up down");
    app.read_with(vcx, |app, _| assert_eq!(app.settings.search.selected(), 1));
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert_eq!(query(&app, vcx), "");
    assert!(shown(vcx, "settings-page-calls"));
    app.read_with(vcx, |app, _| assert!(app.settings.open()));
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    app.read_with(vcx, |app, _| assert!(!app.settings.open()));
}

#[gpui_kit::test]
fn closing_settings_drops_the_search_text_for_the_next_open(cx: &mut TestAppContext) {
    let (app, _, mut vcx) = new_app(cx, 1100.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.open_settings(Some(Page::Calls), cx);
        cx.notify();
    });
    frames(vcx);
    vcx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-f"
    } else {
        "ctrl-f"
    });
    vcx.simulate_input("notif");
    frames(vcx);
    assert_eq!(query(&app, vcx), "notif");
    app.update(vcx, |app, cx| {
        app.close_settings();
        cx.notify();
    });
    frames(vcx);
    app.update(vcx, |app, cx| {
        app.open_settings(None, cx);
        cx.notify();
    });
    frames(vcx);
    assert_eq!(query(&app, vcx), "");
    assert!(shown(vcx, "settings-sidebar"));
}

#[gpui_kit::test]
fn a_narrow_window_shows_results_in_place_of_the_list(cx: &mut TestAppContext) {
    let (app, _, mut vcx) = new_app(cx, 600.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.open_settings(None, cx);
        cx.notify();
    });
    frames(vcx);
    vcx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-f"
    } else {
        "ctrl-f"
    });
    vcx.simulate_input("language");
    frames(vcx);
    assert!(shown(vcx, "settings-search-results"));
    assert!(!shown(vcx, "settings-sidebar"));
    vcx.simulate_keystrokes("enter");
    frames(vcx);
    assert!(shown(vcx, "settings-page-language"));
}

#[gpui_kit::test]
fn account_rows_open_their_editors(cx: &mut TestAppContext) {
    let (app, shell, mut vcx) = new_app_sized(cx, 1100., 1600.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.demo_settings(Page::Account, cx);
        cx.notify();
    });
    frames(vcx);
    vcx.update(|window, cx| window.click("settings-row-name", cx));
    assert_eq!(open_dialog(&shell, vcx), Some(DialogKind::EditProfile));
    app.update(vcx, |app, cx| app.close_edit_profile_dialog(cx));
    assert_eq!(open_dialog(&shell, vcx), None);
    vcx.update(|window, cx| window.click("settings-row-name-color", cx));
    assert!(open_dialog(&shell, vcx).is_some());
    app.read_with(vcx, |app, _| assert!(app.settings.open()));
}

#[gpui_kit::test]
fn notifications_live_on_their_page_and_reset_asks_first(cx: &mut TestAppContext) {
    let (app, shell, mut vcx) = new_app_sized(cx, 1100., 3000.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.demo_settings(Page::Account, cx);
        cx.notify();
    });
    frames(vcx);
    app.update(vcx, |app, cx| {
        app.show_settings_page(Page::Notifications, cx)
    });
    frames(vcx);
    assert!(shown(vcx, "settings-page-notifications"));
    assert_eq!(open_dialog(&shell, vcx), None, "no box opens over the page");

    vcx.update(|window, cx| window.click("settings-row-reset-notifications", cx));
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.notify.notifications_confirm.is_some()));

    // Leaving the page drops the pending reset.
    app.update(vcx, |app, cx| app.show_settings_page(Page::Account, cx));
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.notify.notifications_confirm.is_none()));
}

#[gpui_kit::test]
fn privacy_rules_open_over_the_page_and_esc_closes_them_first(cx: &mut TestAppContext) {
    let (app, _, mut vcx) = new_app_sized(cx, 1100., 2400.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.demo_settings(Page::Account, cx);
        app.show_settings_page(Page::Privacy, cx);
    });
    frames(vcx);
    assert!(shown(vcx, "settings-page-privacy"));
    vcx.update(|window, cx| window.click("privacy-rule-userPrivacySettingShowStatus", cx));
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.privacy.layer.editor().is_some()));

    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.privacy.layer.editor().is_none()));
    assert!(shown(vcx, "settings-page-privacy"), "the page stays");
}

#[gpui_kit::test]
fn auto_download_box_opens_in_the_page_and_leaving_drops_it(cx: &mut TestAppContext) {
    let (app, _, mut vcx) = new_app_sized(cx, 1100., 2400.);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, window, cx| {
        app.demo_ready_storage_usage(window, cx)
    });
    frames(vcx);
    assert!(shown(vcx, "settings-page-data"));
    let open = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        app.read_with(vcx, |app, _| app.settings.auto_download_editor.is_open())
    };
    vcx.update(|window, cx| window.click("auto-download-open-private", cx));
    frames(vcx);
    assert!(open(&app, vcx));
    vcx.update(|window, cx| window.click("auto-download-cancel", cx));
    frames(vcx);
    assert!(!open(&app, vcx), "cancel returns to the overview");

    vcx.update(|window, cx| window.click("auto-download-open-channels", cx));
    frames(vcx);
    assert!(open(&app, vcx));
    app.update(vcx, |app, cx| app.show_settings_page(Page::Connection, cx));
    frames(vcx);
    assert!(!open(&app, vcx), "leaving the page closes the box");
    assert!(shown(vcx, "settings-page-connection"));
}

#[gpui_kit::test]
fn devices_page_esc_leaves_session_details_before_the_page(cx: &mut TestAppContext) {
    let (app, _, mut vcx) = new_app_sized(cx, 1100., 2400.);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, window, cx| app.demo_ready_sessions(window, cx));
    frames(vcx);
    assert!(shown(vcx, "settings-page-devices"));
    app.update(vcx, |app, cx| {
        let first = app
            .session()
            .and_then(|s| s.settings.sessions.data())
            .and_then(|list| list.first().map(|s| s.id));
        if let Some(id) = first {
            app.privacy.devices.open_details(id);
        }
        cx.notify();
    });
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.privacy.devices.details().is_some()));

    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.privacy.devices.details().is_none()));
    assert!(shown(vcx, "settings-page-devices"), "the page stays");
}

/// Round 8, 2i: an armed "Press a key" goes with the Calls page. Left
/// armed, the next key typed anywhere became the push-to-talk key.
#[gpui_kit::test]
fn leaving_the_calls_page_disarms_the_push_to_talk_capture(cx: &mut TestAppContext) {
    let (app, _shell, mut vcx) = new_app(cx, 1100.);
    let vcx = &mut vcx;
    let armed = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        app.read_with(vcx, |app, _| app.preferences.keybinding.ptt_armed())
    };
    app.update(vcx, |app, cx| {
        app.open_settings(Some(Page::Calls), cx);
        app.preferences.keybinding.toggle_ptt_capture();
        app.switch_settings_page(Page::Privacy, cx);
    });
    assert!(!armed(&app, vcx), "another page");
    app.update(vcx, |app, cx| {
        app.switch_settings_page(Page::Calls, cx);
        app.preferences.keybinding.toggle_ptt_capture();
        app.close_settings();
    });
    assert!(!armed(&app, vcx), "Settings closed");
}

#[gpui_kit::test]
fn the_reset_statistics_confirm_does_not_come_back_with_the_page(cx: &mut TestAppContext) {
    use crate::ui::dialogs::data_extra::NetworkReset;
    let (app, _, mut vcx) = new_app_sized(cx, 1100., 2400.);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, window, cx| {
        app.demo_ready_storage_usage(window, cx)
    });
    frames(vcx);
    app.update(vcx, |app, _| {
        app.privacy.extra.network_reset = NetworkReset::Confirming;
    });
    app.update(vcx, |app, cx| app.show_settings_page(Page::Connection, cx));
    frames(vcx);
    app.update(vcx, |app, cx| app.show_settings_page(Page::DataStorage, cx));
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.privacy.extra.network_reset.clone()),
        NetworkReset::Idle,
        "Reset is not armed again"
    );
}

#[gpui_kit::test]
fn clear_selected_keeps_the_ticks_until_the_clear_went_out(cx: &mut TestAppContext) {
    use crate::ui::dialogs::local_storage::StorageClear;
    let (app, _, mut vcx) = new_app_sized(cx, 1100., 2400.);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, window, cx| {
        app.demo_ready_storage_usage(window, cx)
    });
    frames(vcx);
    app.update(vcx, |app, cx| {
        app.settings.storage_selected.insert("fileTypePhoto");
        app.settings.storage_confirm = Some(StorageClear::Selected);
        app.run_storage_clear(cx);
    });
    // The demo "sends" it: the ticks go with a clear that went out.
    assert!(app.read_with(vcx, |app, _| app.settings.storage_selected.is_empty()));
}

#[gpui_kit::test]
fn a_session_box_whose_session_left_the_list_is_not_a_layer(cx: &mut TestAppContext) {
    let (app, _, mut vcx) = new_app(cx, 1100.);
    let vcx = &mut vcx;
    frames(vcx);
    app.update(vcx, |app, _| {
        app.privacy.devices.open_details(i64::MAX);
    });
    assert!(
        !app.read_with(vcx, |app, _| app.sessions_layer_open()),
        "Esc is not spent on an invisible layer"
    );
}

#[gpui_kit::test]
fn sidebar_items_use_stable_page_ids(cx: &mut TestAppContext) {
    let (app, _, mut vcx) = new_app(cx, 1100.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.open_settings(Some(Page::Account), cx);
        cx.notify();
    });
    frames(vcx);
    assert!(shown(vcx, "settings-sidebar"));
    assert!(shown(vcx, "settings-page-account"));
    app.update(vcx, |app, cx| {
        app.show_settings_page(Page::Calls, cx);
        cx.notify();
    });
    frames(vcx);
    assert!(shown(vcx, "settings-page-calls"));
    app.read_with(vcx, |app, _| {
        assert_eq!(app.settings.page(), Some(Page::Calls));
    });
}

fn click(vcx: &mut VisualTestContext, id: &'static str) {
    vcx.update(|window, cx| window.click(id, cx));
    frames(vcx);
}

fn media_prefs(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> quill::settings::MediaPrefs {
    app.read_with(vcx, |app, _| {
        app.session()
            .map(|session| session.settings.media_prefs.clone())
            .unwrap_or_default()
    })
}

fn found(vcx: &mut VisualTestContext, selector: &'static str) -> bool {
    vcx.update(|window, _| window.try_find(selector).is_some())
}

#[gpui_kit::test]
fn autoplay_for_clips_is_in_battery_and_animations_not_in_the_downloads(cx: &mut TestAppContext) {
    let (app, _, mut vcx) = new_app_sized(cx, 1100., 1800.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.open_settings(Some(Page::Power), cx);
        cx.notify();
    });
    frames(vcx);
    let ids = [
        "media-pref-autoplay-videos",
        "media-pref-autoplay-gifs",
        "media-pref-autoplay-video-messages",
    ];
    for id in ids {
        assert!(found(vcx, id), "{id} is on Battery and Animations");
    }
    // Each switch changes its own preference and no other one, and an old
    // file without the round video switch reads as the videos one until it
    // is touched.
    let before = media_prefs(&app, vcx);
    assert!(before.autoplay_videos && before.autoplay_gifs && before.autoplay_video_messages());
    click(vcx, "media-pref-autoplay-gifs");
    let prefs = media_prefs(&app, vcx);
    assert!(!prefs.autoplay_gifs && prefs.autoplay_videos && prefs.autoplay_video_messages());
    click(vcx, "media-pref-autoplay-video-messages");
    let prefs = media_prefs(&app, vcx);
    assert!(!prefs.autoplay_video_messages() && prefs.autoplay_videos);
    click(vcx, "media-pref-autoplay-videos");
    let prefs = media_prefs(&app, vcx);
    assert!(!prefs.autoplay_videos && !prefs.autoplay_gifs);
    // The Chats page no longer has them, nor does Data & Storage.
    for page in [Page::Chats, Page::DataStorage] {
        app.update(vcx, |app, cx| app.show_settings_page(page, cx));
        frames(vcx);
        for id in ids {
            assert!(!found(vcx, id), "{id} is not on {page:?}");
        }
    }
}
