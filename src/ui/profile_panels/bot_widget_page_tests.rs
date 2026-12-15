//! GPUI UI tests for the Bot Profile Widget page (TDLib 1.8.72):
//! - When `ChatPrefs::message_widgets` is `Off`, opening a bot with
//!   `botInfo.profile_widget` shows the standard bot profile plus the opt-in
//!   card (`bot-widget-opt-in-card`) that opens the widget consent dialog.
//! - When widgets are `On` and `!is_bot_started`, opening the bot renders the
//!   profile widget page (`bot-widget-page`) with its header and sticky Start
//!   bar (`bot-widget-start-bar`), and records `has_viewer == false` and
//!   non-zero bottom `contentSafeArea`.
//! - When `is_bot_started` flips `true`, the sticky Start bar disappears,
//!   `contentSafeArea.bottom` drops to `0.0`, and `has_viewer` flips `true`.
//! - Restricted bots fall back to the standard bot info page even when widgets
//!   are `On`.

use crate::ui::app::QuillApp;
use crate::ui::keybindings::bind_keys;
use crate::ui::profile_modal::MODAL_WIDTH;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::{DialogKind, QuillShell};
use crate::ui::shell_layout::INFO_PANEL_WIDTH;
use crate::ui::widgets_state::WidgetStorage;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, Modifiers, TestAppContext, VisualTestContext, px, size};
use quill::message_widget::{Permission, WidgetKey};
use quill::state::InfoPanelTarget;
use quill::telegram::envelope::{BotInfo, BotProfileWidget, MessageSender, ParsedUser};

const BOT_ID: i64 = 77_001;

fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, Entity<QuillShell>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-chats");
    let handle = cx.open_window(size(px(1100.), px(900.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        let shell = cx.new(|_| QuillShell::new(view.clone()));
        *slot_in.borrow_mut() = Some((view, shell.clone()));
        Root::new(shell, window, cx)
    });
    let (app, shell) = slot.borrow().clone().expect("the app view");
    let vcx = VisualTestContext::from_window(handle.into(), cx);
    (app, shell, vcx)
}

fn frames(vcx: &mut VisualTestContext) {
    vcx.update(|_, cx| cx.set_reduce_motion(true));
    vcx.run_until_parked();
    for _ in 0..2 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
    vcx.run_until_parked();
}

fn find(vcx: &mut VisualTestContext, selector: &'static str) -> bool {
    vcx.debug_bounds(selector).is_some()
}

fn click(vcx: &mut VisualTestContext, selector: &'static str) {
    let bounds = vcx.debug_bounds(selector).expect(selector);
    vcx.simulate_click(bounds.center(), Modifiers::default());
    frames(vcx);
}

fn seed_bot_with_widget(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    is_bot_started: bool,
    restriction_reason: &str,
) {
    let restriction_reason = restriction_reason.to_string();
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        session.users.insert(
            BOT_ID,
            ParsedUser {
                id: BOT_ID,
                first_name: "WidgetBot".into(),
                username: "widgetbot".into(),
                is_bot: true,
                restriction_reason,
                ..ParsedUser::default()
            },
        );
        session.bots.bot_info.insert(
            BOT_ID,
            Some(BotInfo {
                short_description: "Interactive bot".into(),
                profile_widget: Some(BotProfileWidget {
                    html: "<div>Hello profile</div>".into(),
                    public_data: "{}".into(),
                    chat_data: "{}".into(),
                    is_bot_started,
                    can_send_queries: true,
                    can_send_background_queries: false,
                }),
                ..BotInfo::default()
            }),
        );
        cx.notify();
    });
}

#[gpui_kit::test]
fn bot_profile_widget_shows_opt_in_card_when_widgets_are_off(cx: &mut TestAppContext) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("bot-widget-off");
    let (app, shell, mut vcx) = new_app(cx);
    seed_bot_with_widget(&app, &mut vcx, false, "");

    app.update_in(&mut vcx, |app, window, cx| {
        app.set_chat_prefs(cx, |prefs| prefs.message_widgets = Permission::Off);
        app.open_info_panel_target(InfoPanelTarget::User(BOT_ID), window, cx);
    });
    frames(&mut vcx);

    assert!(
        find(&mut vcx, "bot-widget-opt-in-card"),
        "standard bot profile shows opt-in card when widgets are off"
    );
    assert!(
        !find(&mut vcx, "bot-widget-page"),
        "widget page must not render while widgets are off"
    );
    assert!(
        app.read_with(&vcx, |app, _| app.widgets.entries.is_empty()),
        "no widget entry created while widgets are off"
    );

    click(&mut vcx, "bot-widget-opt-in-btn");
    assert_eq!(
        shell.read_with(&vcx, |shell, _| shell.open_dialog.kind()),
        Some(DialogKind::WidgetConsent),
        "clicking opt-in button opens the widget consent warning"
    );
}

#[gpui_kit::test]
fn bot_profile_widget_renders_sticky_start_bar_and_hides_it_after_start(cx: &mut TestAppContext) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("bot-widget-start");
    let (app, _shell, mut vcx) = new_app(cx);
    seed_bot_with_widget(&app, &mut vcx, false, "");

    app.update_in(&mut vcx, |app, window, cx| {
        // Keep the test deterministic by preventing native runtime thread spawn.
        app.widgets.storage = WidgetStorage::Forgotten;
        app.set_chat_prefs(cx, |prefs| prefs.message_widgets = Permission::On);
        app.open_info_panel_target(InfoPanelTarget::User(BOT_ID), window, cx);
    });
    frames(&mut vcx);

    assert!(
        find(&mut vcx, "bot-widget-page"),
        "bot profile widget page renders when widgets are enabled"
    );
    assert!(
        find(&mut vcx, "bot-widget-page-header"),
        "top bar with bot name and actions renders"
    );
    assert!(
        find(&mut vcx, "bot-widget-start-bar"),
        "sticky Start bar renders while !is_bot_started"
    );
    let key = WidgetKey::bot_profile(BOT_ID);
    app.read_with(&vcx, |app, _| {
        let entry = app.widgets.entries.get(&key).expect("profile widget noted");
        assert!(entry.presence.is_shown());
        assert!(!entry.identity.as_ref().expect("identity").has_viewer);
        let (_, csa) = entry.profile_layout.expect("profile layout");
        assert!(csa.top > 0.0);
        assert!(
            csa.bottom > 0.0,
            "bottom safe area reserves sticky Start bar"
        );
    });

    // Simulate TDLib updateUserFullInfo flipping `is_bot_started` to true.
    seed_bot_with_widget(&app, &mut vcx, true, "");
    frames(&mut vcx);

    assert!(
        find(&mut vcx, "bot-widget-page"),
        "widget page stays rendered after bot starts"
    );
    assert!(
        !find(&mut vcx, "bot-widget-start-bar"),
        "sticky Start bar hides once is_bot_started is true"
    );
    app.read_with(&vcx, |app, _| {
        let entry = app.widgets.entries.get(&key).expect("profile widget entry");
        assert!(entry.identity.as_ref().expect("identity").has_viewer);
        let (_, csa) = entry.profile_layout.expect("profile layout");
        assert_eq!(
            csa.bottom, 0.0,
            "bottom safe area clears when Start bar hides"
        );
    });
}

#[gpui_kit::test]
fn restricted_bot_falls_back_to_standard_profile(cx: &mut TestAppContext) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("bot-widget-restricted");
    let (app, _shell, mut vcx) = new_app(cx);
    seed_bot_with_widget(&app, &mut vcx, true, "Restricted in your country");

    app.update_in(&mut vcx, |app, window, cx| {
        app.widgets.storage = WidgetStorage::Forgotten;
        app.set_chat_prefs(cx, |prefs| prefs.message_widgets = Permission::On);
        app.open_info_panel_target(InfoPanelTarget::User(BOT_ID), window, cx);
    });
    frames(&mut vcx);

    assert!(
        !find(&mut vcx, "bot-widget-page"),
        "restricted bots must not render a profile widget"
    );
    assert!(
        !find(&mut vcx, "bot-widget-opt-in-card"),
        "restricted bots do not show the opt-in card either"
    );
}

#[gpui_kit::test]
fn bot_profile_widget_fits_info_panel_inner_width_and_tracks_viewport_height(
    cx: &mut TestAppContext,
) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("bot-widget-width");
    let (app, _shell, mut vcx) = new_app(cx);
    seed_bot_with_widget(&app, &mut vcx, false, "");

    app.update_in(&mut vcx, |app, window, cx| {
        app.widgets.storage = WidgetStorage::Forgotten;
        app.set_chat_prefs(cx, |prefs| prefs.message_widgets = Permission::On);
        app.open_info_panel_target(InfoPanelTarget::User(BOT_ID), window, cx);
    });
    frames(&mut vcx);
    // One extra pass so the paint probe's deferred notify lands and reconciles.
    frames(&mut vcx);

    let viewport = vcx
        .debug_bounds("bot-widget-page-viewport")
        .expect("bot widget viewport bounds");
    let placeholder = vcx
        .debug_bounds("bot-widget-placeholder")
        .expect("bot widget placeholder bounds");
    let measured_w = f32::from(viewport.size.width).floor();
    let measured_h = f64::from(f32::from(viewport.size.height).floor());
    assert!(
        measured_w > 0.0 && measured_w <= INFO_PANEL_WIDTH,
        "info panel viewport width {measured_w} must fit inside INFO_PANEL_WIDTH ({INFO_PANEL_WIDTH})"
    );
    assert!(
        placeholder.right() <= viewport.right(),
        "widget canvas ({:?}) must not overflow viewport right edge ({:?})",
        placeholder.right(),
        viewport.right()
    );

    let key = WidgetKey::bot_profile(BOT_ID);
    let initial_vh = app.read_with(&vcx, |app, _| {
        let entry = app.widgets.entries.get(&key).expect("profile widget entry");
        let host_width = entry.presence.width();
        assert_eq!(
            host_width, measured_w,
            "bot profile widget host must receive the measured inner info panel width"
        );
        assert!(
            host_width <= INFO_PANEL_WIDTH,
            "host width {host_width} must not exceed INFO_PANEL_WIDTH ({INFO_PANEL_WIDTH})"
        );
        let (vh, _) = entry.profile_layout.expect("profile layout");
        assert_eq!(
            vh, measured_h,
            "viewportHeight must match measured viewport height"
        );
        vh
    });

    // Hiding the sticky Start bar expands the viewport height; verify forwarding updates.
    seed_bot_with_widget(&app, &mut vcx, true, "");
    frames(&mut vcx);
    frames(&mut vcx);

    let taller_viewport = vcx
        .debug_bounds("bot-widget-page-viewport")
        .expect("taller bot widget viewport bounds");
    let taller_h = f64::from(f32::from(taller_viewport.size.height).floor());
    assert!(
        taller_h > initial_vh,
        "viewport height should grow when sticky Start bar hides ({taller_h} vs {initial_vh})"
    );
    app.read_with(&vcx, |app, _| {
        let entry = app.widgets.entries.get(&key).expect("profile widget entry");
        let (vh, _) = entry.profile_layout.expect("profile layout");
        assert_eq!(vh, taller_h);
    });
}

#[gpui_kit::test]
fn bot_profile_widget_widens_for_profile_modal(cx: &mut TestAppContext) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("bot-widget-modal-width");
    let (app, _shell, mut vcx) = new_app(cx);
    seed_bot_with_widget(&app, &mut vcx, true, "");

    app.update_in(&mut vcx, |app, window, cx| {
        app.widgets.storage = WidgetStorage::Forgotten;
        app.set_chat_prefs(cx, |prefs| prefs.message_widgets = Permission::On);
        app.open_avatar_profile(MessageSender::User { user_id: BOT_ID }, window, cx);
    });
    frames(&mut vcx);
    frames(&mut vcx);

    let viewport = vcx
        .debug_bounds("bot-widget-page-viewport")
        .expect("modal bot widget viewport bounds");
    let placeholder = vcx
        .debug_bounds("bot-widget-placeholder")
        .expect("modal bot widget placeholder bounds");
    let measured_w = f32::from(viewport.size.width).floor();
    assert!(
        measured_w > INFO_PANEL_WIDTH && measured_w <= MODAL_WIDTH,
        "modal viewport width {measured_w} should exceed INFO_PANEL_WIDTH and fit inside MODAL_WIDTH ({MODAL_WIDTH})"
    );
    assert!(
        placeholder.right() <= viewport.right(),
        "modal widget canvas must not overflow viewport right edge"
    );

    let key = WidgetKey::bot_profile(BOT_ID);
    app.read_with(&vcx, |app, _| {
        let entry = app.widgets.entries.get(&key).expect("profile widget entry");
        assert_eq!(entry.presence.width(), measured_w);
    });
}
