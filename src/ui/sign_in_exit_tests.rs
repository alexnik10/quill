//! Leaving a sign-in in the window (#1590, #1591): Back from any sign-in
//! step returns to the account it was added from and deletes the added
//! one; a duplicate sign-in goes to the account it duplicates and leaves
//! that account as it was. Every test works in a temporary app root with
//! an in-memory keychain holding no keys, so no TDLib client opens.
use crate::ui::app::QuillApp;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use crate::ui::sign_in_exit::DuplicateSignIn;
use gpui_kit::component::Root;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, px, size};
use quill::credentials::TelegramCredentials;
use quill::ids::AccountKey;
use quill::platform::MemorySecretStore;
use quill::settings::{
    AccountPaths, active_account, add_account_to_sign_in, is_signing_in, list_accounts,
    pending_deletes, set_active_account,
};
use quill::telegram::envelope::AuthorizationState;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(800.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(
                window,
                cx,
                None,
                Some(ScreenshotDemo::named("wait-password")),
            )
        });
        let shell = cx.new(|_| QuillShell::new(view.clone()));
        *slot_in.borrow_mut() = Some(view);
        Root::new(shell, window, cx)
    });
    let app = slot.borrow().clone().expect("the app view");
    (app, VisualTestContext::from_window(handle.into(), cx))
}

fn run_for(vcx: &mut VisualTestContext, ms: u64) {
    for _ in 0..(ms / 20).max(1) {
        vcx.executor().advance_clock(Duration::from_millis(20));
        vcx.run_until_parked();
    }
}

fn database(root: &Path, key: &AccountKey) {
    let db = AccountPaths::for_root(root, key).tdlib_database;
    std::fs::create_dir_all(&db).unwrap();
    std::fs::write(db.join("td.binlog"), b"x").unwrap();
}

/// A temporary app root with the signed-in primary account and
/// `account-1` added from it, on screen and not signed in yet.
fn root_adding() -> (PathBuf, AccountKey) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let root = std::env::temp_dir().join(format!(
        "quill-sign-in-exit-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let added = add_account_to_sign_in(&root, "Second", &AccountKey::primary()).unwrap();
    set_active_account(&root, &added).unwrap();
    database(&root, &AccountKey::primary());
    database(&root, &added);
    (root, added)
}

/// Point `app` at `root`, with `key` on screen in `auth`.
fn show(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    root: &Path,
    key: &AccountKey,
    auth: AuthorizationState,
) {
    let root = root.to_path_buf();
    let key = key.clone();
    app.update_in(vcx, |app, _, _| {
        app.background.test_root = Some(root);
        let store = MemorySecretStore::new();
        app.background.secrets = Arc::new(move || Box::new(store.clone()));
        app.credentials = Some(TelegramCredentials {
            api_id: 1,
            api_hash: "unit-test-hash-not-for-network".into(),
        });
        let mut session =
            quill::state::Session::new(key, Arc::new(quill::diagnostics::MemorySink::new()));
        session.auth = auth;
        session.my_user_id = Some(5);
        app.demo_session = Some(Box::new(session));
    });
}

fn listed(root: &Path) -> Vec<AccountKey> {
    list_accounts(root).into_iter().map(|r| r.key).collect()
}

/// Back from `auth`: the primary account is the startup account again,
/// the added one is out of the list, and its folder goes once nothing has
/// it open. The primary account's folder stays.
fn back_from(cx: &mut TestAppContext, auth: AuthorizationState) {
    let (app, mut vcx) = new_app(cx);
    let (root, added) = root_adding();
    show(&app, &mut vcx, &root, &added, auth);
    app.update_in(&mut vcx, |app, window, cx| {
        let back = app.sign_in_escape().expect("a way back");
        assert_eq!(back.key, AccountKey::primary());
        app.leave_sign_in(&back, window, cx);
    });
    assert_eq!(active_account(&root), AccountKey::primary());
    assert_eq!(listed(&root), vec![AccountKey::primary()]);
    run_for(&mut vcx, 400);
    assert!(!AccountPaths::for_root(&root, &added).root.exists());
    assert!(pending_deletes(&root).is_empty());
    assert!(AccountPaths::for_root(&root, &AccountKey::primary()).database_exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[gpui_kit::test]
fn back_from_the_password_step_returns_to_the_primary_account(cx: &mut TestAppContext) {
    back_from(
        cx,
        AuthorizationState::WaitPassword {
            has_recovery_email: true,
        },
    );
}

#[gpui_kit::test]
fn back_from_the_phone_step_returns_to_the_primary_account(cx: &mut TestAppContext) {
    back_from(cx, AuthorizationState::WaitPhoneNumber);
}

#[gpui_kit::test]
fn back_from_the_code_step_returns_to_the_primary_account(cx: &mut TestAppContext) {
    back_from(
        cx,
        AuthorizationState::WaitCode {
            code_length: Some(5),
            delivery: Default::default(),
        },
    );
}

#[gpui_kit::test]
fn back_from_the_qr_step_returns_to_the_primary_account(cx: &mut TestAppContext) {
    back_from(
        cx,
        AuthorizationState::WaitOtherDeviceConfirmation {
            link: "tg://login?token=x".into(),
        },
    );
}

#[gpui_kit::test]
fn back_from_the_email_step_returns_to_the_primary_account(cx: &mut TestAppContext) {
    back_from(cx, AuthorizationState::WaitEmailAddress);
}

#[gpui_kit::test]
fn back_from_the_registration_step_returns_to_the_primary_account(cx: &mut TestAppContext) {
    back_from(cx, AuthorizationState::WaitRegistration { terms: None });
}

/// #1591: the account on screen signed in as a user another account
/// already is. The next frame switches to that account with a note, and
/// the duplicate goes with its folder; the existing account keeps its
/// place, its name and its folder.
#[gpui_kit::test]
fn a_duplicate_sign_in_goes_to_the_existing_account(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let (root, added) = root_adding();
    show(&app, &mut vcx, &root, &added, AuthorizationState::Ready);
    app.update_in(&mut vcx, |app, window, cx| {
        app.background.duplicate_sign_in = Some(DuplicateSignIn {
            account: added.clone(),
            existing: AccountKey::primary(),
        });
        // What the next frame runs first (`flush_background_accounts`).
        app.flush_duplicate_sign_in(window, cx);
        assert!(app.background.duplicate_sign_in.is_none());
        assert_eq!(
            app.connection.note().text(),
            quill::lang::tr(quill::lang::keys::Q_MISC_ACCOUNT_ALREADY_SIGNED_IN)
        );
    });
    assert_eq!(active_account(&root), AccountKey::primary());
    assert_eq!(listed(&root), vec![AccountKey::primary()]);
    assert_eq!(list_accounts(&root)[0].display_name, "Primary");
    run_for(&mut vcx, 400);
    assert!(!AccountPaths::for_root(&root, &added).root.exists());
    assert!(AccountPaths::for_root(&root, &AccountKey::primary()).database_exists());
    let _ = std::fs::remove_dir_all(&root);
}

/// An account being added keeps its Back while its connection starts or
/// has failed; a listed account restoring its session (signed in, as far
/// as anyone knows) gets none, so a click cannot switch away from it.
#[gpui_kit::test]
fn back_while_connecting_only_for_an_account_being_added(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let (root, added) = root_adding();
    for auth in [
        AuthorizationState::WaitTdlibParameters,
        AuthorizationState::Closed,
    ] {
        show(&app, &mut vcx, &root, &added, auth.clone());
        app.read_with(&vcx, |app, _| assert!(app.sign_in_escape().is_some()));
        show(&app, &mut vcx, &root, &AccountKey::primary(), auth);
        app.read_with(&vcx, |app, _| assert!(app.sign_in_escape().is_none()));
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// A temporary app root with two listed accounts, each with a local
/// database: the primary one signed in as user 5 (its recorded owner,
/// no client running yet) and `account-1` on screen.
fn root_listed() -> (PathBuf, AccountKey) {
    let (root, _) = root_adding();
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let other = quill::settings::add_account(&root, "Second").unwrap();
    set_active_account(&root, &other).unwrap();
    database(&root, &AccountKey::primary());
    database(&root, &other);
    quill::account_data::write_owner(&root, &AccountKey::primary(), 5).unwrap();
    (root, other)
}

/// `account-1` reached Ready as user 5 by `origin`.
fn signed_in(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    root: &Path,
    key: &AccountKey,
    origin: quill::account_data::SignInOrigin,
) {
    show(app, vcx, root, key, AuthorizationState::Ready);
    app.update_in(vcx, |app, _, _| {
        if let Some(session) = app.demo_session.as_deref_mut() {
            session.sign_in_origin = origin;
        }
        let before = AuthorizationState::WaitPassword {
            has_recovery_email: false,
        };
        app.after_sign_in(&before, &AuthorizationState::Ready);
    });
}

/// #1591 for an account already in the list (signed out, then signed in
/// again as someone another account already is): the switch goes to that
/// account, and the slot stays in the list with its folder (only its new
/// session is logged out). The other account counts while its client is
/// not running yet, by its recorded owner.
#[gpui_kit::test]
fn a_fresh_duplicate_on_a_listed_account_keeps_its_slot(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let (root, other) = root_listed();
    signed_in(
        &app,
        &mut vcx,
        &root,
        &other,
        quill::account_data::SignInOrigin::Fresh,
    );
    app.update_in(&mut vcx, |app, window, cx| {
        assert_eq!(
            app.background.duplicate_sign_in,
            Some(DuplicateSignIn {
                account: other.clone(),
                existing: AccountKey::primary(),
            })
        );
        app.flush_duplicate_sign_in(window, cx);
    });
    assert_eq!(active_account(&root), AccountKey::primary());
    run_for(&mut vcx, 400);
    assert_eq!(listed(&root), vec![AccountKey::primary(), other.clone()]);
    assert!(AccountPaths::for_root(&root, &other).database_exists());
    let _ = std::fs::remove_dir_all(&root);
}

/// A session TDLib resumed signed in before this run: it is never taken
/// for a duplicate, whoever else is signed in.
#[gpui_kit::test]
fn a_resumed_session_is_not_checked_for_duplicates(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let (root, other) = root_listed();
    signed_in(
        &app,
        &mut vcx,
        &root,
        &other,
        quill::account_data::SignInOrigin::Resumed,
    );
    app.read_with(&vcx, |app, _| {
        assert!(app.background.duplicate_sign_in.is_none());
    });
    let _ = std::fs::remove_dir_all(&root);
}

/// Who counts as signed in elsewhere: an account whose client found it
/// signed out, or that has no local database, is not, even with an owner
/// recorded; one whose client failed to start still is.
#[gpui_kit::test]
fn signed_out_accounts_are_not_duplicates(cx: &mut TestAppContext) {
    use crate::ui::background_accounts::{BackgroundClient, ClientStage, Down};
    let (app, mut vcx) = new_app(cx);
    let (root, other) = root_listed();
    show(&app, &mut vcx, &root, &other, AuthorizationState::Ready);
    let keys = |app: &QuillApp| -> Vec<AccountKey> {
        app.signed_in_others(&other)
            .into_iter()
            .map(|account| account.key)
            .collect()
    };
    app.update_in(&mut vcx, |app, _, _| {
        assert_eq!(keys(app), vec![AccountKey::primary()], "by its owner");
        for (down, counts) in [
            (Down::SignedOut, false),
            (Down::NeedsSignIn, false),
            (Down::Failed("no network".into()), true),
        ] {
            app.background.clients_mut().clear();
            app.background.clients_mut().push(BackgroundClient {
                key: AccountKey::primary(),
                stage: ClientStage::Down(down),
                unread: Default::default(),
            });
            assert_eq!(!keys(app).is_empty(), counts);
        }
        app.background.clients_mut().clear();
    });
    let db = AccountPaths::for_root(&root, &AccountKey::primary()).tdlib_database;
    std::fs::remove_dir_all(&db).unwrap();
    app.read_with(&vcx, |app, _| {
        assert!(keys(app).is_empty(), "no database, nobody signed in");
    });
    let _ = std::fs::remove_dir_all(&root);
}

/// An added account that signs in as nobody else here stays: no switch
/// is due and the next start keeps it.
#[gpui_kit::test]
fn a_new_account_that_signs_in_stays(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let (root, added) = root_adding();
    show(&app, &mut vcx, &root, &added, AuthorizationState::Ready);
    app.update_in(&mut vcx, |app, _, _| {
        let before = AuthorizationState::WaitPassword {
            has_recovery_email: false,
        };
        app.after_sign_in(&before, &AuthorizationState::Ready);
        assert!(app.background.duplicate_sign_in.is_none());
        assert!(app.sign_in_escape().is_none(), "signed in: no Back");
    });
    assert!(!is_signing_in(&root, &added));
    assert!(quill::settings::abandon_sign_ins(&root).unwrap().is_empty());
    assert_eq!(active_account(&root), added);
    let _ = std::fs::remove_dir_all(&root);
}
