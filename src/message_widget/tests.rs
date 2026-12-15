use super::storage::{self, QUOTA_BYTES, Stored};
use super::surface::{ContentSafeArea, PAGE_MAX_HEIGHT, SafeArea, Surface};
use super::*;
use crate::telegram::envelope::TdError;

fn key(message: i64) -> WidgetKey {
    WidgetKey::Message {
        chat_id: ChatId(5),
        message_id: MessageId(message),
    }
}

fn entry(message: i64, live: bool, visible: bool, hidden_at: u64) -> PoolEntry {
    PoolEntry {
        key: key(message),
        live,
        visible,
        hidden_at,
    }
}

#[test]
fn a_bubble_launches_in_its_chat_place_with_no_page_fields() {
    let mut options = serde_json::json!({"width": 320});
    let band = ContentSafeArea {
        bottom: 18.0,
        corner_right: 46.0,
        ..ContentSafeArea::default()
    };
    Surface::Message.write_options(band, &mut options);
    assert_eq!(
        options,
        serde_json::json!({
            "width": 320,
            "surface": "message",
            "maxHeight": 600.0,
            "contentSafeArea": {"top": 0.0, "right": 0.0, "bottom": 18.0, "left": 0.0,
                                "cornerLeft": 0.0, "cornerRight": 46.0},
        })
    );
}

#[test]
fn a_profile_page_launches_with_its_edges_viewport_and_page_ceiling() {
    let mut options = serde_json::json!({"width": 390});
    let page = Surface::Profile {
        safe_area: SafeArea {
            top: 44.0,
            bottom: 34.0,
            ..SafeArea::default()
        },
        viewport_height: 844.0,
    };
    let chrome = ContentSafeArea {
        top: 56.0,
        bottom: 72.0,
        ..ContentSafeArea::default()
    };
    page.write_options(chrome, &mut options);
    assert_eq!(options["surface"], "profile");
    assert_eq!(options["maxHeight"], f64::from(PAGE_MAX_HEIGHT));
    assert_eq!(
        options["safeArea"],
        serde_json::json!({"top": 44.0, "right": 0.0, "bottom": 34.0, "left": 0.0})
    );
    assert_eq!(options["viewportHeight"], 844.0);
    assert_eq!(options["contentSafeArea"]["top"], 56.0);
    assert_eq!(options["contentSafeArea"]["bottom"], 72.0);
    assert_eq!(options["width"], 390);
}

#[test]
fn the_place_never_turns_options_that_are_not_an_object_into_one() {
    let mut options = serde_json::Value::Null;
    Surface::Message.write_options(ContentSafeArea::default(), &mut options);
    assert!(options.is_null());
}

#[test]
fn the_live_widget_hidden_longest_is_released_first() {
    let entries = [
        entry(1, true, false, 30),
        entry(2, true, false, 10),
        entry(3, true, true, 0),
        entry(4, false, false, 1),
    ];
    assert_eq!(victim(&entries), Some(key(2)));
}

#[test]
fn widgets_on_screen_are_never_released() {
    let entries = [entry(1, true, true, 0), entry(2, false, false, 3)];
    assert_eq!(victim(&entries), None);
}

#[test]
fn every_visible_widget_gets_a_sandbox() {
    assert_eq!(capacity(3), MAX_LIVE);
    assert_eq!(capacity(11), 11);
}

fn error(code: i32) -> TdError {
    TdError::from_code(code)
}

#[test]
fn query_failures_map_as_telegram_desktop_tells_the_widget() {
    assert_eq!(QueryFailure::of(&error(502)), QueryFailure::Timeout);
    let mut named = error(400);
    named.server_type = Some("WIDGET_RESPONSE_TIMEOUT".into());
    assert_eq!(QueryFailure::of(&named), QueryFailure::Timeout);
    assert_eq!(QueryFailure::of(&error(429)), QueryFailure::RateLimited);
    assert_eq!(QueryFailure::of(&error(400)), QueryFailure::Failed);
    assert_eq!(QueryFailure::Timeout.code(), 1);
    assert_eq!(QueryFailure::Failed.code(), 3);
}

#[test]
fn poll_periods_are_held_to_bounds() {
    assert_eq!(poll_period(0), DEFAULT_POLL_PERIOD);
    assert_eq!(poll_period(-4), DEFAULT_POLL_PERIOD);
    assert_eq!(poll_period(1), Duration::from_secs(5));
    assert_eq!(poll_period(90), Duration::from_secs(90));
    assert_eq!(poll_period(99_999), Duration::from_secs(3600));
}

#[test]
fn a_widget_opens_at_its_fixed_then_last_height() {
    assert_eq!(initial_height(240, Some(90.0)), 240.0);
    assert_eq!(initial_height(9000, None), MAX_HEIGHT);
    assert_eq!(initial_height(0, Some(90.0)), 90.0);
    assert_eq!(initial_height(0, Some(4000.0)), PLACEHOLDER_HEIGHT);
    assert_eq!(initial_height(0, None), PLACEHOLDER_HEIGHT);
}

#[test]
fn a_card_takes_the_bots_width_within_the_bubble() {
    assert_eq!(card_width(0, 430.0), 430.0);
    assert_eq!(card_width(120, 430.0), MIN_WIDTH);
    assert_eq!(card_width(320, 430.0), 320.0);
    assert_eq!(card_width(900, 430.0), 430.0);
    assert_eq!(card_width(120, 150.0), 150.0);
}

#[test]
fn stopped_and_failed_both_show_the_stopped_label() {
    assert!(
        Lifecycle::<()>::Stopped {
            reason: "cpu".into(),
            streak: 1
        }
        .is_stopped()
    );
    assert!(
        Lifecycle::<()>::Failed {
            reason: "bundle".into()
        }
        .is_stopped()
    );
    assert!(!Lifecycle::<()>::Released.is_stopped());
    let loading = |runtime: u8| Lifecycle::Loading { runtime, streak: 1 };
    assert!(loading(0).is_live() && Lifecycle::Running(0).is_live());
    assert!(!Lifecycle::<u8>::Due { streak: 0 }.is_live());
    assert_eq!(loading(7).started(), Lifecycle::Running(7));
    assert_eq!(Lifecycle::<u8>::Released.started(), Lifecycle::Released);
}

/// Stops in a row travel with the restart and are gone once it runs: two
/// stops in a row end the restarts, a run in between starts the count over.
#[test]
fn the_stop_streak_lives_in_the_stage_and_resets_when_it_runs() {
    let running: Lifecycle<u8> = Lifecycle::Running(1);
    let first = running.stopped("cpu".into(), true);
    assert_eq!(first.streak(), 1);
    assert_eq!(first.restarts_on_return(), Some(1));
    // Restarted: the streak rides through Due and Loading.
    let waiting = Lifecycle::<u8>::Due { streak: 1 };
    let loading = Lifecycle::Loading {
        runtime: 2,
        streak: waiting.streak(),
    };
    let second = loading.stopped("cpu".into(), true);
    assert_eq!(second.streak(), MAX_CRASHES);
    assert_eq!(second.restarts_on_return(), None, "gave up");
    // A run that gets its first frame starts over.
    let ran = loading.started();
    assert_eq!(ran.stopped("cpu".into(), true).streak(), 1);
    // Never on screen, or released: starts at once.
    assert_eq!(Lifecycle::<u8>::Idle.restarts_on_return(), Some(0));
    assert_eq!(Lifecycle::<u8>::Released.restarts_on_return(), Some(0));
    // No frame to keep: it could not start.
    assert!(matches!(
        running.stopped("bundle".into(), false),
        Lifecycle::Failed { .. }
    ));
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("quill-widget-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn storage_round_trips_and_an_empty_one_leaves_no_file() {
    let dir = temp_dir("round-trip");
    let mut stored = Stored::default();
    stored.local.insert("tab".into(), "2".into());
    stored.height = Some(212.0);
    storage::save(&dir, key(9), &stored).unwrap();
    assert_eq!(storage::load(&dir, key(9)), stored);
    assert_eq!(storage::load(&dir, key(10)), Stored::default());
    storage::save(&dir, key(9), &Stored::default()).unwrap();
    assert!(!storage::file(&dir, key(9)).exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn storage_over_the_quota_or_out_of_bounds_is_not_restored() {
    let dir = temp_dir("bounds");
    std::fs::create_dir_all(&dir).unwrap();
    let big = "x".repeat(QUOTA_BYTES + 1);
    let text = format!("{{\"local\":{{\"k\":\"{big}\"}},\"height\":9000.0}}");
    std::fs::write(storage::file(&dir, key(3)), text).unwrap();
    assert_eq!(storage::load(&dir, key(3)), Stored::default());
    std::fs::write(storage::file(&dir, key(4)), b"not json").unwrap();
    assert_eq!(storage::load(&dir, key(4)), Stored::default());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_storage_commit_past_the_quota_or_to_an_unknown_area_is_refused() {
    let mut fits = storage::Area::new();
    fits.insert("k".into(), "x".repeat(QUOTA_BYTES - 1));
    assert_eq!(
        storage::commit("local", fits.clone()),
        Some((storage::AreaName::Local, fits.clone()))
    );
    assert_eq!(
        storage::commit("session", fits.clone()),
        Some((storage::AreaName::Session, fits.clone()))
    );
    assert_eq!(storage::commit("", fits.clone()), None);
    assert_eq!(storage::commit("Local", fits.clone()), None);
    assert_eq!(storage::commit("indexedDB", fits), None);
    let mut over = storage::Area::new();
    over.insert("k".into(), "x".repeat(QUOTA_BYTES));
    assert_eq!(storage::commit("local", over.clone()), None);
    assert_eq!(storage::commit("session", over), None);
}

#[test]
fn bot_profile_storage_path_is_isolated_and_allows_page_heights() {
    let dir = temp_dir("profile-isolation");
    let msg_key = WidgetKey::Message {
        chat_id: ChatId(42),
        message_id: MessageId(100),
    };
    let profile_key = WidgetKey::BotProfile { bot_user_id: 42 };
    assert_eq!(
        storage::file(&dir, profile_key)
            .file_name()
            .and_then(|n| n.to_str()),
        Some("profile_42.json")
    );
    assert_ne!(
        storage::file(&dir, msg_key),
        storage::file(&dir, profile_key)
    );

    let mut stored = Stored::default();
    stored.local.insert("theme".into(), "compact".into());
    stored.height = Some(1200.0);
    storage::save(&dir, profile_key, &stored).unwrap();
    assert_eq!(
        storage::load(&dir, profile_key),
        stored,
        "profile widgets may persist heights up to PAGE_MAX_HEIGHT"
    );
    assert_eq!(storage::load(&dir, msg_key), Stored::default());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bot_profile_context_hides_viewer_and_queries_before_start_and_never_exposes_wallet() {
    use super::surface::{WidgetViewer, bot_profile_context_json};
    use crate::telegram::envelope::BotProfileWidget;

    let viewer = WidgetViewer {
        id: 500,
        first_name: "Ada".into(),
        last_name: String::new(),
        username: "ada".into(),
        is_premium: true,
    };

    let pre_start = BotProfileWidget {
        html: "<p>hi</p>".into(),
        public_data: String::new(),
        chat_data: String::new(),
        is_bot_started: false,
        can_send_queries: true,
        can_send_background_queries: true,
    };
    let ctx = bot_profile_context_json(&pre_start, Some(&viewer));
    assert_eq!(ctx["canQuery"], false);
    assert_eq!(ctx["backgroundQuery"], false);
    assert!(ctx.get("viewer").is_none(), "no viewer before bot start");
    assert!(ctx.get("wallet").is_none(), "wallet must never be exposed");

    let started = BotProfileWidget {
        is_bot_started: true,
        ..pre_start
    };
    let ctx = bot_profile_context_json(&started, Some(&viewer));
    assert_eq!(ctx["canQuery"], true);
    assert_eq!(ctx["backgroundQuery"], true);
    assert!(ctx.get("wallet").is_none(), "wallet must never be exposed");
    assert_eq!(ctx["viewer"]["id"], 500);
    assert_eq!(ctx["viewer"]["firstName"], "Ada");
    assert!(ctx["viewer"]["lastName"].is_null());
    assert_eq!(ctx["viewer"]["username"], "ada");
    assert_eq!(ctx["viewer"]["isPremium"], true);
}
