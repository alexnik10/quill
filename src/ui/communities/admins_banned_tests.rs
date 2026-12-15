//! GPUI UI tests for TDLib 1.8.72 community administrators & banned members
//! dialogs and info-panel entry rows.
use super::admins::{admin_candidates, admin_rights_summary, ordered_admins};
use super::banned::banned_by_subtitle;
use super::{Ask, CommunityBox};
use crate::ui::app::QuillApp;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, px, size};
use quill::state::fetch::Fetch;
use quill::state::{BannedMemberList, CommunityBannedState, InfoPanelTarget};
use quill::telegram::envelope::{
    CommunityAdminRights, MessageSender, ParsedCommunityAdmin, ParsedCommunityBannedMember,
};

const RUSTACEANS: i64 = 900;

fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-communities");
    let handle = cx.open_window(size(px(1100.), px(800.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app = slot.borrow().clone().expect("the app view");
    (app, VisualTestContext::from_window(handle.into(), cx))
}

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..2 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

#[test]
fn admin_helpers_order_creator_first_and_summarize_rights() {
    let creator = ParsedCommunityAdmin {
        user_id: 20,
        is_creator: true,
        can_be_edited: false,
        rights: CommunityAdminRights::ALL,
    };
    let editor = ParsedCommunityAdmin {
        user_id: 5,
        is_creator: false,
        can_be_edited: true,
        rights: CommunityAdminRights {
            can_change_info: true,
            can_edit_chat_list: false,
            can_promote_members: false,
            can_ban_members: true,
        },
    };
    let ordered = ordered_admins(&[editor.clone(), creator.clone()]);
    assert_eq!(ordered[0].user_id, 20);
    assert_eq!(ordered[1].user_id, 5);
    assert_eq!(admin_rights_summary(&creator), "Owner");
    let summary = admin_rights_summary(&editor);
    assert!(summary.contains("Edit Community Name"), "{summary}");
    assert!(summary.contains("Ban Members"), "{summary}");
    assert!(!summary.contains("Edit Group List"), "{summary}");
}

#[test]
fn banned_subtitle_formats_user_and_date() {
    assert_eq!(banned_by_subtitle(None, 1_700_000_000), None);
    let without_date = banned_by_subtitle(Some("Alice"), 0).expect("subtitle");
    assert!(without_date.contains("Alice"), "{without_date}");
    let with_date = banned_by_subtitle(Some("Alice"), 1_700_000_000).expect("subtitle");
    assert!(with_date.starts_with("Banned by Alice on "), "{with_date}");
}

#[gpui_kit::test]
fn community_info_panel_and_admins_flow_render(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    frames(&mut vcx);

    // Seed administrators on the demo session and open the info panel.
    app.update(&mut vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        session.communities.administrators.insert(
            RUSTACEANS,
            Fetch::Ready(vec![
                ParsedCommunityAdmin {
                    user_id: 1,
                    is_creator: true,
                    can_be_edited: false,
                    rights: CommunityAdminRights::ALL,
                },
                ParsedCommunityAdmin {
                    user_id: 2,
                    is_creator: false,
                    can_be_edited: true,
                    rights: CommunityAdminRights {
                        can_change_info: true,
                        can_edit_chat_list: true,
                        can_promote_members: false,
                        can_ban_members: false,
                    },
                },
            ]),
        );
        let candidates = admin_candidates(session, RUSTACEANS, "");
        assert!(!candidates.iter().any(|(id, _)| *id == 1 || *id == 2));
        cx.notify();
    });

    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_info_panel_target(InfoPanelTarget::Community(RUSTACEANS), window, cx);
        });
    });
    frames(&mut vcx);

    // Open Administrators dialog.
    app.update(&mut vcx, |app, cx| {
        app.open_community_administrators(RUSTACEANS, cx);
    });
    frames(&mut vcx);
    app.read_with(&vcx, |app, _| {
        assert!(matches!(
            app.admin.community.flow.open,
            Some(CommunityBox::Admins {
                community_id: RUSTACEANS
            })
        ));
    });

    // Open Admin Rights editor and Dismiss confirmation.
    app.update(&mut vcx, |app, cx| {
        app.show_community_box(
            CommunityBox::EditAdminRights {
                community_id: RUSTACEANS,
                user_id: 2,
                rights: CommunityAdminRights {
                    can_change_info: true,
                    can_edit_chat_list: true,
                    can_promote_members: false,
                    can_ban_members: true,
                },
                can_be_edited: true,
                is_new: false,
                ask: Ask::Idle,
            },
            cx,
        );
    });
    frames(&mut vcx);

    app.update(&mut vcx, |app, cx| {
        app.show_community_box(
            CommunityBox::ConfirmPromoteAdmin {
                community_id: RUSTACEANS,
                user_id: 3,
            },
            cx,
        );
    });
    frames(&mut vcx);

    app.update(&mut vcx, |app, cx| {
        app.show_community_box(
            CommunityBox::ConfirmDismissAdmin {
                community_id: RUSTACEANS,
                user_id: 2,
                ask: Ask::Idle,
            },
            cx,
        );
    });
    frames(&mut vcx);
}

#[gpui_kit::test]
fn community_banned_dialog_renders_rows_and_search(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    frames(&mut vcx);

    app.update(&mut vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        let mut banned_state = CommunityBannedState::default();
        banned_state.list = Fetch::Ready(BannedMemberList {
            members: vec![ParsedCommunityBannedMember {
                member: MessageSender::User { user_id: 3 },
                banned_by_user_id: 1,
                ban_date: 1_700_000_000,
            }],
            total_count: 1,
        });
        session
            .communities
            .banned_members
            .insert(RUSTACEANS, banned_state);
        cx.notify();
    });

    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_community_banned_members(RUSTACEANS, window, cx);
        });
    });
    frames(&mut vcx);

    app.read_with(&vcx, |app, _| {
        assert!(matches!(
            app.admin.community.flow.open,
            Some(CommunityBox::Banned {
                community_id: RUSTACEANS,
                ..
            })
        ));
    });
}
