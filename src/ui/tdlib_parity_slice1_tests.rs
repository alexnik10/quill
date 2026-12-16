//! End-to-end GPUI UI and permutation-matrix tests for TDLib parity slice #1.

use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::chat_theme::set_theme_mode;
use crate::ui::dialogs::ProfileDialog;
use crate::ui::keybindings::bind_keys;
use crate::ui::reactions::apply_ready_reactions;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use crate::ui::tdlib_parity_slice1_demo::{
    PARITY_CHANNEL_CHAT, PARITY_CHECKLIST_CHAT, PARITY_CHECKLIST_MSG, PARITY_DL_ACTIVE,
    PARITY_DL_DONE, PARITY_DL_PAUSED, PARITY_FORUM_CHAT, PARITY_FORUM_TOPIC, PARITY_PRIVATE_CHAT,
    PARITY_SECRET_CHAT, PARITY_SUGGEST_USER,
};
use gpui_kit::component::{Root, ThemeMode};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, Modifiers, TestAppContext, VisualTestContext, point, px, size};
use quill::composer::DraftTopic;
use quill::density::Density;
use quill::folder_icons::FolderTabsView;
use quill::glass::{GlassCoverage, Glassiness, Material};
use quill::ids::MessageId;
use quill::layout_style::LayoutStyle;
use quill::local_time::now_unix;
use quill::profile_tab::ProfileTab;
use quill::search_filters::local_day_number;
use quill::state::{CalendarMode, DownloadClearScope, InfoPanelTarget, Session};
use quill::telegram::envelope::ChatKind;
use std::cell::Cell;
use std::rc::Rc;

#[derive(Clone, Copy)]
struct MatrixVariant {
    name: &'static str,
    layout: LayoutStyle,
    material: Material,
    glassiness: GlassCoverage,
    density: Density,
    width: f32,
    height: f32,
    folder_tabs: FolderTabsView,
    theme: ThemeMode,
}

const MATRIX: [MatrixVariant; 5] = [
    MatrixVariant {
        name: "classic-solid-std-wide-top-light",
        layout: LayoutStyle::Classic,
        material: Material::Solid,
        glassiness: GlassCoverage::Notch(Glassiness::Accents),
        density: Density::Standard,
        width: 1200.,
        height: 800.,
        folder_tabs: FolderTabsView::Top,
        theme: ThemeMode::Light,
    },
    MatrixVariant {
        name: "classic-solid-std-wide-top-dark",
        layout: LayoutStyle::Classic,
        material: Material::Solid,
        glassiness: GlassCoverage::Notch(Glassiness::Accents),
        density: Density::Standard,
        width: 1200.,
        height: 800.,
        folder_tabs: FolderTabsView::Top,
        theme: ThemeMode::Dark,
    },
    MatrixVariant {
        name: "floating-glass-compact-wide-left-dark",
        layout: LayoutStyle::Floating,
        material: Material::Glass,
        glassiness: GlassCoverage::Notch(Glassiness::Full),
        density: Density::Compact,
        width: 1200.,
        height: 800.,
        folder_tabs: FolderTabsView::Left,
        theme: ThemeMode::Dark,
    },
    MatrixVariant {
        name: "floating-glass-compact-narrow-left-light",
        layout: LayoutStyle::Floating,
        material: Material::Glass,
        glassiness: GlassCoverage::Notch(Glassiness::Full),
        density: Density::Compact,
        width: 520.,
        height: 720.,
        folder_tabs: FolderTabsView::Left,
        theme: ThemeMode::Light,
    },
    MatrixVariant {
        name: "classic-glass-compact-narrow-top-dark",
        layout: LayoutStyle::Classic,
        material: Material::Glass,
        glassiness: GlassCoverage::Notch(Glassiness::Full),
        density: Density::Compact,
        width: 520.,
        height: 720.,
        folder_tabs: FolderTabsView::Top,
        theme: ThemeMode::Dark,
    },
];

fn open_app_failed() -> bool {
    false
}

fn open_app(
    cx: &mut TestAppContext,
    tag: &'static str,
) -> Option<(Entity<QuillApp>, Entity<QuillShell>, VisualTestContext)> {
    quill::settings::use_isolated_app_root(quill::scratch::process_dir(tag));
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    crate::ui::interface_zoom::set_initial_zoom(1.);
    let app_slot: Rc<Cell<Option<Entity<QuillApp>>>> = Rc::new(Cell::new(None));
    let shell_slot: Rc<Cell<Option<Entity<QuillShell>>>> = Rc::new(Cell::new(None));
    let app_out = app_slot.clone();
    let shell_out = shell_slot.clone();
    let demo = ScreenshotDemo::named("ready-chats");
    let handle = cx.open_window(size(px(1200.), px(800.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        let shell = cx.new(|_| QuillShell::new(view.clone()));
        app_out.set(Some(view));
        shell_out.set(Some(shell.clone()));
        Root::new(shell, window, cx)
    });
    let app = app_slot.take()?;
    let shell = shell_slot.take()?;
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    frames(&mut vcx);
    Some((app, shell, vcx))
}

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..3 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

fn apply_variant(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, v: MatrixVariant) {
    vcx.simulate_resize(size(px(v.width), px(v.height)));
    app.update_in(vcx, |app, window, cx| {
        set_theme_mode(v.theme, Some(window), cx);
        if v.width >= 760. {
            app.frame.sidebar.pin();
        }
        app.set_appearance(cx, |a| {
            a.layout = v.layout;
            a.material = v.material;
            a.glassiness = v.glassiness;
            a.density = v.density;
            a.folder_tabs_view = v.folder_tabs;
        });
    });
    frames(vcx);
}

fn with_demo_session(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    f: impl FnOnce(&QuillApp, &mut Session),
) {
    app.update_in(vcx, |app, _, cx| {
        if let Some(mut session) = app.demo_session.take() {
            f(app, &mut session);
            app.demo_session = Some(session);
        }
        cx.notify();
    });
}

fn assert_id_present(vcx: &mut VisualTestContext, id: &'static str, variant: &str) {
    let found = vcx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    });
    assert!(found, "expected element `{id}` in variant `{variant}`");
}

fn assert_debug_present(vcx: &mut VisualTestContext, selector: &'static str, variant: &str) {
    vcx.update(|window, cx| window.render_frame(cx));
    assert!(
        vcx.debug_bounds(selector).is_some(),
        "expected debug bounds `{selector}` in variant `{variant}`"
    );
}

#[gpui_kit::test]
fn checklist_edit_matrix_and_preserves_completion(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("parity-checklist-edit");
    let Some((app, shell, mut vcx)) = open_app(cx, "parity-checklist-edit") else {
        assert!(open_app_failed(), "open_app must initialize QuillApp");
        return;
    };
    let vcx = &mut vcx;

    with_demo_session(&app, vcx, |app, session| {
        app.seed_parity_checklist(session);
        session.open_chat(PARITY_CHECKLIST_CHAT);
    });
    app.update_in(vcx, |app, window, cx| {
        app.sync_chat_ui(cx);
        app.open_checklist_edit(PARITY_CHECKLIST_CHAT, PARITY_CHECKLIST_MSG, window, cx);
    });
    frames(vcx);

    for v in MATRIX {
        apply_variant(&app, vcx, v);
        assert!(
            shell.read_with(vcx, |s, _| {
                s.open_dialog == Some(crate::ui::shell::DialogKind::ChecklistBox)
            }),
            "ChecklistBox open in `{}`",
            v.name
        );
        assert_id_present(vcx, "checklist-others-add", v.name);
        assert_id_present(vcx, "checklist-others-mark", v.name);
        assert_id_present(vcx, "checklist-create", v.name);
        assert_id_present(vcx, "checklist-cancel", v.name);
    }

    let ok = app.read_with(vcx, |app, cx| {
        app.chat_ui.checklist_dialog.as_ref().is_some_and(|dialog| {
            let draft = dialog.edit_draft(cx);
            draft.tasks.len() == 3
                && draft
                    .tasks
                    .first()
                    .is_some_and(|t| t.existing_id == Some(1))
                && draft.others_can_add_tasks
                && draft.others_can_mark_tasks
        })
    });
    assert!(
        ok,
        "checklist edit draft preserves existing task ids and flags"
    );
}

#[gpui_kit::test]
fn downloads_queue_controls_matrix_and_actions(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("parity-downloads-controls");
    let Some((app, _shell, mut vcx)) = open_app(cx, "parity-downloads-controls") else {
        assert!(open_app_failed(), "open_app must initialize QuillApp");
        return;
    };
    let vcx = &mut vcx;

    with_demo_session(&app, vcx, |app, session| {
        app.seed_parity_downloads(session);
    });
    app.update_in(vcx, |app, _, cx| {
        app.chat_list.downloads_panel_open = true;
        cx.notify();
    });
    frames(vcx);

    for v in MATRIX {
        apply_variant(&app, vcx, v);
        assert_id_present(vcx, "downloads-panel-close", v.name);
        assert_id_present(vcx, "downloads-pause-all", v.name);
        assert_id_present(vcx, "downloads-clear-all", v.name);
    }

    app.update_in(vcx, |app, _, cx| app.toggle_all_downloads_paused(true, cx));
    frames(vcx);
    assert_id_present(vcx, "downloads-resume-all", "paused-all");

    app.update_in(vcx, |app, window, cx| {
        app.open_clear_downloads_box(window, cx)
    });
    frames(vcx);
    for v in MATRIX {
        apply_variant(&app, vcx, v);
        assert_id_present(vcx, "downloads-clear-scope-all", v.name);
        assert_id_present(vcx, "downloads-clear-scope-active", v.name);
        assert_id_present(vcx, "downloads-clear-scope-completed", v.name);
        assert_id_present(vcx, "downloads-clear-delete-cache", v.name);
    }

    app.update_in(vcx, |app, _, cx| {
        app.clear_all_downloads(DownloadClearScope::OnlyCompleted, false, cx);
    });
    frames(vcx);
    let counts = app.read_with(vcx, |app, _| {
        let s = app.session();
        (
            s.is_some_and(|s| {
                s.media
                    .downloads
                    .is_downloading(PARITY_DL_ACTIVE, &s.media.files)
            }),
            s.is_some_and(|s| {
                s.media
                    .downloads
                    .is_downloading(PARITY_DL_PAUSED, &s.media.files)
            }),
            s.is_some_and(|s| s.media.downloads.is_listed(PARITY_DL_DONE)),
        )
    });
    assert_eq!(counts, (true, true, false));
}

#[gpui_kit::test]
fn clear_all_drafts_matrix_and_secret_exclusion(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("parity-clear-drafts");
    let Some((app, _shell, mut vcx)) = open_app(cx, "parity-clear-drafts") else {
        assert!(open_app_failed(), "open_app must initialize QuillApp");
        return;
    };
    let vcx = &mut vcx;

    with_demo_session(&app, vcx, |app, session| {
        app.seed_parity_drafts(session);
    });
    app.update_in(vcx, |app, _, cx| app.open_data_storage(cx));
    frames(vcx);

    for v in MATRIX {
        apply_variant(&app, vcx, v);
        assert_id_present(vcx, "data-clear-drafts-open", v.name);
    }

    app.update_in(vcx, |app, window, cx| app.open_clear_drafts_box(window, cx));
    frames(vcx);
    for v in MATRIX {
        apply_variant(&app, vcx, v);
        assert_id_present(vcx, "clear-drafts-exclude-secret", v.name);
    }

    app.update_in(vcx, |app, window, cx| {
        app.clear_all_drafts_now(true, window, cx);
    });
    frames(vcx);
    let remaining_after_exclude = app.read_with(vcx, |app, _| {
        let s = app.session();
        (
            s.and_then(|s| s.draft_for(PARITY_PRIVATE_CHAT, DraftTopic::Chat))
                .is_some(),
            s.and_then(|s| s.draft_for(PARITY_SECRET_CHAT, DraftTopic::Chat))
                .is_some(),
        )
    });
    assert_eq!(remaining_after_exclude, (false, true));

    app.update_in(vcx, |app, window, cx| {
        app.clear_all_drafts_now(false, window, cx);
    });
    frames(vcx);
    let remaining_after_all = app.read_with(vcx, |app, _| {
        app.session()
            .and_then(|s| s.draft_for(PARITY_SECRET_CHAT, DraftTopic::Chat))
            .is_some()
    });
    assert!(!remaining_after_all);
}

#[gpui_kit::test]
fn clear_recent_reactions_matrix_and_clearing(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("parity-clear-reactions");
    let Some((app, _shell, mut vcx)) = open_app(cx, "parity-clear-reactions") else {
        assert!(open_app_failed(), "open_app must initialize QuillApp");
        return;
    };
    let vcx = &mut vcx;

    app.update_in(vcx, |app, window, cx| {
        if let Some(mut session) = app.demo_session.take() {
            apply_ready_reactions(&mut session, &app.demo_ui.sink, &app.demo_ui.seq);
            crate::ui::demos::reaction_fixtures::seed_reaction_options(
                &mut session,
                PARITY_PRIVATE_CHAT,
                MessageId(101),
            );
            if let Some(opts) = session
                .stickers
                .message_reaction_options
                .ready_mut(PARITY_PRIVATE_CHAT, MessageId(101))
            {
                opts.recent = ["❤", "👍", "🔥"]
                    .into_iter()
                    .map(|e| quill::state::ReactionChoice::Emoji(e.to_string()))
                    .collect();
            }
            app.demo_session = Some(session);
        }
        app.open_reaction_selector(
            PARITY_PRIVATE_CHAT,
            MessageId(101),
            point(px(420.), px(220.)),
            window,
            cx,
        );
    });
    frames(vcx);

    for v in MATRIX {
        apply_variant(&app, vcx, v);
        assert_id_present(vcx, "reaction-panel-clear-recent", v.name);
    }

    app.update_in(vcx, |app, _, cx| {
        assert!(app.pickers.media_panel.reaction().is_some_and(|t| {
            t.chat_id == PARITY_PRIVATE_CHAT && t.message_id == MessageId(101)
        }));
        app.clear_recent_reactions_now(cx);
    });
    frames(vcx);
    let gone = vcx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find("reaction-panel-clear-recent").is_none()
    });
    assert!(
        gone,
        "clear button disappears once recent reactions are empty"
    );
}

#[gpui_kit::test]
fn forum_topic_notifications_matrix_and_reset(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("parity-topic-notify");
    let Some((app, shell, mut vcx)) = open_app(cx, "parity-topic-notify") else {
        assert!(open_app_failed(), "open_app must initialize QuillApp");
        return;
    };
    let vcx = &mut vcx;

    with_demo_session(&app, vcx, |app, session| {
        app.seed_parity_forum(session);
        session.open_chat(PARITY_FORUM_CHAT);
        session.select_topic(PARITY_FORUM_CHAT, PARITY_FORUM_TOPIC);
    });
    app.update_in(vcx, |app, _, cx| {
        app.sync_chat_ui(cx);
        app.open_mute_menu_for_topic(PARITY_FORUM_CHAT, PARITY_FORUM_TOPIC, cx);
    });
    frames(vcx);

    for v in MATRIX {
        apply_variant(&app, vcx, v);
        assert!(
            shell.read_with(vcx, |s, _| {
                s.open_dialog == Some(crate::ui::shell::DialogKind::MuteMenu)
            }),
            "MuteMenu open in `{}`",
            v.name
        );
        assert_id_present(vcx, "forum-topic-notify-toggle", v.name);
        assert_id_present(vcx, "notif-preview-toggle", v.name);
        assert_id_present(vcx, "topic-notif-reset-defaults", v.name);
    }

    app.update_in(vcx, |app, _, cx| {
        app.apply_forum_topic_mute(PARITY_FORUM_CHAT, PARITY_FORUM_TOPIC, 3600, cx);
        app.apply_forum_topic_preview(PARITY_FORUM_CHAT, PARITY_FORUM_TOPIC, false, cx);
    });
    frames(vcx);
    let customized = app.read_with(vcx, |app, _| {
        let s = app.session()?;
        let info = s
            .threads
            .forum_topics
            .topic(PARITY_FORUM_CHAT.0, PARITY_FORUM_TOPIC)?;
        Some((
            s.effective_forum_topic_muted(PARITY_FORUM_CHAT, info),
            s.effective_forum_topic_preview_allowed(PARITY_FORUM_CHAT, info),
        ))
    });
    assert_eq!(customized, Some((true, false)));

    app.update_in(vcx, |app, _, cx| {
        app.apply_forum_topic_reset(PARITY_FORUM_CHAT, PARITY_FORUM_TOPIC, cx);
    });
    frames(vcx);
    let reset = app.read_with(vcx, |app, _| {
        let s = app.session()?;
        let info = s
            .threads
            .forum_topics
            .topic(PARITY_FORUM_CHAT.0, PARITY_FORUM_TOPIC)?;
        Some((
            s.effective_forum_topic_muted(PARITY_FORUM_CHAT, info),
            s.effective_forum_topic_preview_allowed(PARITY_FORUM_CHAT, info),
        ))
    });
    assert_eq!(reset, Some((false, true)));
}

#[gpui_kit::test]
fn suggest_user_birthday_matrix_and_eligibility(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("parity-suggest-birthday");
    let Some((app, _shell, mut vcx)) = open_app(cx, "parity-suggest-birthday") else {
        assert!(open_app_failed(), "open_app must initialize QuillApp");
        return;
    };
    let vcx = &mut vcx;

    with_demo_session(&app, vcx, |app, session| {
        app.seed_parity_suggest_user(session);
    });
    app.update_in(vcx, |app, window, cx| {
        app.open_info_panel_target(InfoPanelTarget::User(PARITY_SUGGEST_USER), window, cx);
    });
    frames(vcx);

    for v in MATRIX {
        apply_variant(&app, vcx, v);
        assert_debug_present(vcx, "info-birthday-suggest", v.name);
    }

    // Ineligible user (own user id) refuses to open Suggest Birthday.
    let self_id = app.read_with(vcx, |app, _| app.session().and_then(|s| s.my_user_id));
    if let Some(me) = self_id {
        app.update_in(vcx, |app, window, cx| {
            app.open_suggest_birthday_dialog(me, window, cx);
        });
        let opened_self = app.read_with(vcx, |app, _| {
            matches!(app.dialogs.profile_dialog, Some(ProfileDialog::Birthday(_)))
        });
        assert!(
            !opened_self,
            "suggest birthday must not open for own profile"
        );
    }

    app.update_in(vcx, |app, window, cx| {
        app.open_suggest_birthday_dialog(PARITY_SUGGEST_USER, window, cx);
        if let Some(ProfileDialog::Birthday(dialog)) = &app.dialogs.profile_dialog {
            dialog
                .day_input
                .update(cx, |i, cx| i.set_value("14", window, cx));
            dialog
                .month_input
                .update(cx, |i, cx| i.set_value("5", window, cx));
        }
    });
    frames(vcx);
    for v in MATRIX {
        apply_variant(&app, vcx, v);
        assert_id_present(vcx, "birthday-save", v.name);
        assert_id_present(vcx, "birthday-cancel", v.name);
    }

    let submitted = app.update_in(vcx, |app, _, cx| app.submit_birthday(false, cx));
    assert!(submitted, "valid suggested birthday submits cleanly");
}

#[gpui_kit::test]
fn channel_main_profile_tab_matrix_and_update(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("parity-channel-main-tab");
    let Some((app, shell, mut vcx)) = open_app(cx, "parity-channel-main-tab") else {
        assert!(open_app_failed(), "open_app must initialize QuillApp");
        return;
    };
    let vcx = &mut vcx;

    with_demo_session(&app, vcx, |app, session| {
        app.seed_parity_channel(session);
        session.open_chat(PARITY_CHANNEL_CHAT);
    });
    app.update_in(vcx, |app, window, cx| {
        app.sync_chat_ui(cx);
        app.open_group_edit_box(PARITY_CHANNEL_CHAT, window, cx);
    });
    frames(vcx);

    for v in MATRIX {
        apply_variant(&app, vcx, v);
        assert!(
            shell.read_with(vcx, |s, _| {
                s.open_dialog == Some(crate::ui::shell::DialogKind::GroupEditBox)
            }),
            "GroupEditBox open in `{}`",
            v.name
        );
        assert_debug_present(vcx, "group-edit-main-tab", v.name);
        assert_id_present(vcx, "group-edit-save", v.name);
    }

    if let Some(row) = vcx.debug_bounds("group-edit-main-tab") {
        vcx.simulate_click(row.center(), Modifiers::default());
    } else {
        app.update_in(vcx, |app, _, cx| app.open_supergroup_main_tab(cx));
    }
    frames(vcx);
    for v in MATRIX {
        apply_variant(&app, vcx, v);
        assert_id_present(vcx, "group-edit-main-tab-back", v.name);
        assert_debug_present(vcx, "channel-main-tab-choice-1", v.name);
    }

    if let Some(choice) = vcx.debug_bounds("channel-main-tab-choice-1") {
        vcx.simulate_click(choice.center(), Modifiers::default());
    }
    frames(vcx);
    let updated = app.read_with(vcx, |app, _| {
        app.session()
            .and_then(|s| s.supergroup_main_profile_tab(PARITY_CHANNEL_CHAT))
    });
    assert_eq!(updated, Some(ProfileTab::Gifts));
}

#[gpui_kit::test]
fn secret_chat_search_matrix(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("parity-secret-search");
    let Some((app, _shell, mut vcx)) = open_app(cx, "parity-secret-search") else {
        assert!(open_app_failed(), "open_app must initialize QuillApp");
        return;
    };
    let vcx = &mut vcx;

    with_demo_session(&app, vcx, |app, session| {
        app.seed_parity_secret_chat(session);
        session.open_chat(PARITY_SECRET_CHAT);
    });
    app.update_in(vcx, |app, window, cx| {
        app.sync_chat_ui(cx);
        app.open_chat_search_ui(window, cx);
        app.search_ui
            .chat_input
            .update(cx, |input, cx| input.set_value("roadmap", window, cx));
        if let Some(mut session) = app.demo_session.take() {
            app.seed_parity_secret_search_hits(&mut session);
            app.demo_session = Some(session);
        }
        cx.notify();
    });
    frames(vcx);

    for v in MATRIX {
        apply_variant(&app, vcx, v);
        assert_id_present(vcx, "chat-search-close", v.name);
        assert_id_present(vcx, "chat-search-older", v.name);
        assert_id_present(vcx, "chat-search-newer", v.name);
        assert_id_present(vcx, "chat-search-calendar", v.name);
        let hits = app.read_with(vcx, |app, _| {
            app.session()
                .map_or(0, |s| s.search.chat_search.hits().len())
        });
        assert_eq!(hits, 2);
    }
}

#[gpui_kit::test]
fn delete_by_date_matrix_and_chat_type_gating(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("parity-delete-by-date");
    let Some((app, _shell, mut vcx)) = open_app(cx, "parity-delete-by-date") else {
        assert!(open_app_failed(), "open_app must initialize QuillApp");
        return;
    };
    let vcx = &mut vcx;

    with_demo_session(&app, vcx, |app, session| {
        app.seed_parity_secret_chat(session);
        app.seed_parity_channel(session);
        app.seed_parity_delete_eligible_chat(session);
        session.open_chat(PARITY_PRIVATE_CHAT);
    });
    app.update_in(vcx, |app, _, cx| {
        app.sync_chat_ui(cx);
        app.open_delete_by_date_calendar(PARITY_SECRET_CHAT, cx);
    });
    let secret_cal_open = app.read_with(vcx, |app, _| {
        app.session()
            .is_some_and(|s| s.search.history_calendar.is_some())
    });
    assert!(
        !secret_cal_open,
        "secret chat must not open delete-by-date calendar"
    );

    app.update_in(vcx, |app, _, cx| {
        app.open_delete_by_date_calendar(PARITY_CHANNEL_CHAT, cx);
    });
    let channel_cal_open = app.read_with(vcx, |app, _| {
        app.session()
            .is_some_and(|s| s.search.history_calendar.is_some())
    });
    assert!(
        !channel_cal_open,
        "supergroup/channel must not open delete-by-date calendar"
    );

    let today = local_day_number(now_unix());
    let first_day = today - 2;
    app.update_in(vcx, |app, _, cx| {
        app.open_delete_by_date_calendar(PARITY_PRIVATE_CHAT, cx);
        app.pick_delete_by_date_day(first_day, cx);
        app.pick_delete_by_date_day(today, cx);
    });
    frames(vcx);

    let cal_mode_ok = app.read_with(vcx, |app, _| {
        app.session().is_some_and(|s| {
            s.search.history_calendar.as_ref().is_some_and(|cal| {
                matches!(cal.mode, CalendarMode::DeleteRange { .. })
                    && cal.selected_range() == Some((first_day, today))
            })
        })
    });
    assert!(cal_mode_ok);

    for v in MATRIX {
        apply_variant(&app, vcx, v);
        assert_id_present(vcx, "jump-date-prev", v.name);
        assert_id_present(vcx, "jump-date-next", v.name);
        assert_id_present(vcx, "delete-by-date-submit", v.name);
    }

    app.update_in(vcx, |app, window, cx| {
        app.close_jump_date_ui(cx);
        app.open_delete_by_date_confirm(PARITY_PRIVATE_CHAT, first_day, today, window, cx);
    });
    frames(vcx);
    for v in MATRIX {
        apply_variant(&app, vcx, v);
        assert_id_present(vcx, "delete-by-date-revoke", v.name);
    }

    let is_private_kind = app.read_with(vcx, |app, _| {
        app.session()
            .and_then(|s| s.chats.get(&PARITY_PRIVATE_CHAT.0))
            .is_some_and(|c| matches!(c.kind, ChatKind::Private { .. }))
    });
    assert!(is_private_kind);
}
