#![deny(clippy::indexing_slicing)]

use super::a11y::A11yExt as _;
use super::app::{PaneMode, QuillApp};
use super::connect_ui::ConnectStage;
use super::message_media::format_bytes;
use super::status_note::StatusNote;
use gpui_kit::base::FocusTrapElement as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyWindowHandle, Context, FocusHandle, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, Task, Window,
    transparent_black,
};
use quill::auth::{AuthAction, AuthView};
use quill::disk_guard::{
    CONFIRM_READ, DataReading, DiskClients, DiskFloors, DiskStage, DiskState, DiskStep, FLOORS,
    data_floors, data_root_device, fall_per_sec, next_read_in, read_data,
};
use quill::lang::{keys, tr, tr_with};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

pub(crate) struct DiskUi {
    /// The state the readings brought, a doubted drop below close, and a
    /// call holding the on-screen client open at Full: one value.
    stage: DiskStage,
    /// What the last reading found: the free space (the one before it
    /// when a reading knew none) and whether TDLib can write the data
    /// folder at all. Replaced whole by each reading.
    seen: Seen,
    floors: DiskFloors,
    /// The wait before the last reading, to measure how fast the disk falls.
    waited: Duration,
    /// How many times this run the full-disk screen went up, each with one
    /// system notification.
    full_notices: u32,
    /// The cached files folder (while it exists) and message database size
    /// read for each account, keyed by it: the screen shows the entry of the
    /// account on screen (`current_account`), so another account's figures
    /// are never drawn for it.
    files: HashMap<quill::ids::AccountKey, AccountFiles>,
    main_window: AnyWindowHandle,
    /// Focus handle for the full-disk modal cover (`disk_full_cover`).
    pub(in crate::ui) cover_focus: FocusHandle,
    /// The poll of the disk, which ends with this value.
    _watcher: Option<Task<()>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DiskCoverFocusEntry {
    Fresh,
    Entered,
}

/// What a reading found, as the screen and the notice read it.
#[derive(Clone, Copy, Default)]
struct Seen {
    free: Option<u64>,
    /// A data folder TDLib cannot write: the same as no room at all.
    unwritable: bool,
}

impl DiskUi {
    pub(crate) fn start(window: &Window, cx: &mut Context<QuillApp>) -> Self {
        // A UI test feeds its readings through `apply_disk_reading`: a read
        // of the machine's own disk would make it pass or fail by how full
        // that disk is.
        let watcher = if cfg!(test) {
            None
        } else {
            quill::settings::safe_app_root().map(|root| {
                // The first read waits for the first frame: its purgeable-space
                // query holds the file cache lock that AppKit's launch takes.
                let (drawn, first_frame) = futures_channel::oneshot::channel::<()>();
                window.on_next_frame(move |_, _| {
                    let _ = drawn.send(());
                });
                watch_disk_space(root, first_frame, cx)
            })
        };
        Self {
            stage: DiskStage::default(),
            seen: Seen::default(),
            floors: FLOORS,
            waited: Duration::ZERO,
            full_notices: 0,
            files: HashMap::new(),
            main_window: window.window_handle(),
            cover_focus: cx.focus_handle(),
            _watcher: watcher,
        }
    }

    pub(super) fn is_full(&self) -> bool {
        self.stage.state() == DiskState::Full
    }

    /// At Full, the on-screen client stays open for its call, and closes
    /// at the first reading after the call ends.
    pub(super) fn held_for_call(&self) -> bool {
        self.stage.held_for_call()
    }

    /// The disk is full and no call holds the on-screen client open.
    fn full_without_call(&self) -> bool {
        self.is_full() && !self.held_for_call()
    }

    pub(super) fn holds_auto_downloads(&self) -> bool {
        self.stage.state() != DiskState::Healthy
    }

    /// A client made after the last reading starts out knowing it, so a
    /// low disk holds its automatic downloads from its first file.
    pub(super) fn seed<S: quill::connect::JsonSender>(
        &self,
        driver: &mut quill::connect::ConnectDriver<S>,
    ) {
        let _ = driver.note_disk(self.stage.state(), self.seen.free, &self.floors);
    }
}

fn watch_disk_space(
    root: PathBuf,
    first_frame: futures_channel::oneshot::Receiver<()>,
    cx: &Context<QuillApp>,
) -> Task<()> {
    // screen-scope: the disk watcher polls for the whole process and applies each
    // reading to whichever client is on screen; every reading names its account.
    QuillApp::spawn_app(cx, async move |this, cx| {
        let _ = first_frame.await;
        let mut device = None;
        loop {
            let folder = root.clone();
            let (reading, floors, seen_on, account) = cx
                .background_executor()
                .spawn(async move {
                    let reading = match demo_reading() {
                        Some(free) => DataReading {
                            free: Some(free),
                            unwritable: false,
                        },
                        None => read_data(&folder, device),
                    };
                    let floors = data_floors(&folder);
                    (
                        reading,
                        floors,
                        data_root_device(&folder),
                        account_files(&folder),
                    )
                })
                .await;
            device = seen_on.or(device);
            let Ok(wait) = this.update(cx, |this, cx| {
                this.note_account_files(account, cx);
                this.apply_data_reading(reading, floors, cx)
            }) else {
                break;
            };
            cx.background_executor().timer(wait).await;
        }
    })
}

/// What [`account_files`] read, and for which account.
pub(super) struct AccountFiles {
    pub(super) account: quill::ids::AccountKey,
    pub(super) cache_folder: Option<PathBuf>,
    pub(super) database_bytes: Option<u64>,
}

/// The on-screen account's cache folder, while it exists, and the size of
/// its message database.
fn account_files(root: &std::path::Path) -> AccountFiles {
    let account = quill::settings::active_account(root);
    let paths = quill::settings::AccountPaths::for_root(root, &account);
    let database = paths
        .database_exists()
        .then(|| quill::disk_guard::database_size(&paths.tdlib_database));
    let files = paths.tdlib_files;
    AccountFiles {
        account,
        cache_folder: files.is_dir().then_some(files),
        database_bytes: database,
    }
}

/// `QUILL_DEMO_DISK_FREE_MB` stands in for the disk in a capture build. It
/// lives here, not in `disk_guard`, so the crash breadcrumb and the open
/// refusal only ever see the real disk.
fn demo_reading() -> Option<u64> {
    if !cfg!(feature = "demo-capture") {
        return None;
    }
    std::env::var("QUILL_DEMO_DISK_FREE_MB")
        .ok()?
        .parse::<u64>()
        .ok()?
        .checked_mul(1 << 20)
}

impl QuillApp {
    /// The cache folder and database size read for an account. Kept under
    /// its own account, so a read that started before a switch and lands
    /// after it never shows for the account now on screen.
    pub(super) fn note_account_files(&mut self, files: AccountFiles, cx: &mut Context<Self>) {
        self.disk.files.insert(files.account.clone(), files);
        cx.notify();
    }

    /// The on-screen account's files.
    fn account_files(&self) -> Option<&AccountFiles> {
        self.disk.files.get(&self.current_account()?)
    }

    /// The on-screen account's message database size, once read.
    pub(super) fn database_bytes(&self) -> Option<u64> {
        self.account_files()?.database_bytes
    }

    /// The lock-screen log out deleted every account: no figure is theirs.
    pub(super) fn disk_accounts_wiped(&mut self) {
        self.disk.files.clear();
    }

    /// The account on screen changed to `account`: its figures from before
    /// go at once (Manage local storage must not show a database that is
    /// gone), and are read now instead of at the next reading, up to 30 s
    /// away.
    pub(super) fn disk_account_switched(
        &mut self,
        account: quill::ids::AccountKey,
        cx: &mut Context<Self>,
    ) {
        self.disk.files.remove(&account);
        cx.notify();
        if cfg!(test) {
            return;
        }
        let Some(root) = quill::settings::safe_app_root() else {
            return;
        };
        // The read is for the screen it starts on: another switch drops it.
        self.spawn_screen(cx, async move |this, cx| {
            let files = cx
                .background_executor()
                .spawn(async move { account_files(&root) })
                .await;
            let _ = this.update(cx, |this, cx| this.note_account_files(files, cx));
        })
        .detach();
    }

    /// A reading with the floors for what the data folders hold now.
    /// Returns how long to wait for the next one.
    pub(super) fn apply_data_reading(
        &mut self,
        reading: DataReading,
        floors: DiskFloors,
        cx: &mut Context<Self>,
    ) -> Duration {
        self.disk.floors = floors;
        // TDLib can write nothing there: the same as no room at all.
        let free = if reading.unwritable {
            Some(0)
        } else {
            reading.free
        };
        let fall = fall_per_sec(self.disk.seen.free, free, self.disk.waited);
        self.apply_reading(free, reading.unwritable, cx);
        let wait = if self.disk.stage.is_doubt() {
            CONFIRM_READ
        } else {
            next_read_in(free, &floors, fall)
        };
        self.disk.waited = wait;
        wait
    }

    #[cfg(test)]
    #[cfg(feature = "demo-capture")]
    pub(super) fn apply_disk_reading(&mut self, free: Option<u64>, cx: &mut Context<Self>) {
        self.apply_reading(free, false, cx);
    }

    /// A reading of `free` (with `unwritable`: the folder cannot be written
    /// and `free` is zero).
    fn apply_reading(&mut self, free: Option<u64>, unwritable: bool, cx: &mut Context<Self>) {
        let shown = self.disk.seen;
        let floors = self.disk.floors;
        let (after, next) = self.disk.stage.read(free, &floors);
        self.disk.seen = Seen {
            free: free.or(shown.free),
            unwritable,
        };
        let mut running = false;
        let repaused = self
            .live
            .as_mut()
            .and_then(|live| live.driver.note_disk(after, free, &floors).ok())
            .unwrap_or(0);
        running |= self.live.is_some();
        for live in self.background.live_clients_mut() {
            running = true;
            let _ = live.driver.note_disk(after, free, &floors);
        }
        if repaused > 0 {
            self.set_note(StatusNote::silent(tr(keys::Q_DISK_DOWNLOAD_NO_ROOM)));
        }
        let room = free.is_some_and(|free| free >= floors.open);
        let retry_starts = self.background.has_refused_start() && room;
        let retry_screen = self.screen_refused() && room && after != DiskState::Full;
        let screen_held = self.disk.held_for_call();
        let before = self.enter_disk_state(after, next, cx);
        let step = before.step(
            after,
            DiskClients {
                running,
                retry_starts,
                screen_held,
            },
        );
        match step {
            DiskStep::Hold => {}
            DiskStep::Close => self.close_clients_for_full_disk(cx),
            DiskStep::Reconnect => self.reconnect_after_disk(cx),
            DiskStep::ReconnectBackground | DiskStep::RetryStarts => {
                self.background.release_refused_starts();
                self.ensure_background_accounts(cx);
            }
        }
        if retry_screen && step != DiskStep::Reconnect {
            self.reconnect_after_disk(cx);
        }
        if before != after
            || self.disk.seen.unwritable != shown.unwritable
            || (self.shows_disk_screen() && self.disk.seen.free != shown.free)
        {
            cx.notify();
        }
    }

    /// The on-screen client was refused below the open floor and waits for
    /// a reading with room.
    fn screen_refused(&self) -> bool {
        matches!(self.auth_demo.stage, ConnectStage::DiskRefused)
    }

    /// The full-disk screen is up: the disk is full, or the on-screen
    /// client was refused (clients already running keep going until a
    /// reading falls below close).
    pub(super) fn shows_disk_screen(&self) -> bool {
        self.disk.full_without_call() || self.screen_refused()
    }

    fn reconnect_after_disk(&mut self, cx: &mut Context<Self>) {
        if self.account.passcode.is_locked() {
            self.auth_demo.stage = ConnectStage::Idle;
            self.account.passcode.connect_at_unlock = self.current_account();
        } else {
            self.start_connection(cx);
        }
    }

    /// `prepare_connect` refused the on-screen client below the open floor.
    /// Only that client waits: the state stays with the readings, so other
    /// running clients close only when a reading falls below close.
    pub(super) fn refuse_screen_open(&mut self, cx: &mut Context<Self>) {
        if !self.shows_disk_screen() {
            self.announce_full_disk(cx);
        }
        self.auth_demo.stage = ConnectStage::DiskRefused;
        cx.notify();
    }

    fn enter_disk_state(
        &mut self,
        after: DiskState,
        next: DiskStage,
        cx: &mut Context<Self>,
    ) -> DiskState {
        let before = self.disk.stage.state();
        self.disk.stage = next;
        if after == DiskState::Full && before != DiskState::Full && !self.screen_refused() {
            self.announce_full_disk(cx);
        }
        if after == DiskState::Healthy && before != DiskState::Healthy {
            self.auto_download_update(cx);
        }
        if after != DiskState::Healthy {
            self.hold_update_download();
        }
        before
    }

    /// The screen goes up: Quill hidden in the tray would otherwise show
    /// nothing, so the main window comes forward and the system shows one
    /// notification.
    fn announce_full_disk(&mut self, cx: &mut Context<Self>) {
        self.bring_main_window_forward(cx);
        self.disk.full_notices += 1;
        let notice = full_disk_notice(self.disk.seen.unwritable);
        let locked = self.account.passcode.is_locked();
        self.show_os_notification(notice, None, None, locked, cx);
    }

    fn bring_main_window_forward(&self, cx: &mut Context<Self>) {
        let main_window = self.disk.main_window;
        cx.defer(move |cx| {
            let _ = main_window.update(cx, |_, window, cx| {
                super::link_inbox::raise_main_window(window, cx);
            });
        });
    }

    fn close_clients_for_full_disk(&mut self, cx: &mut Context<Self>) {
        let held = self
            .live
            .as_ref()
            .is_some_and(|live| live.driver.call_in_progress());
        if held != self.disk.held_for_call() {
            self.disk.stage = self.disk.stage.hold_for_call(held);
            cx.notify();
        }
        self.close_background_clients_later(cx);
        if held {
            return;
        }
        self.flush_leaving_draft(cx);
        // What plays over the chats goes with the client it reads from.
        self.close_media_viewer(cx);
        self.close_story_viewer(cx);
        self.close_context_menus(cx);
        self.close_video_pip(cx);
        self.close_chat_windows_for_switch(cx);
        self.close_screen_client(cx);
        self.set_note(StatusNote::silent(""));
    }

    /// The full-disk screen, under the title bar and over whatever else
    /// the window holds, so no layer left open can hide it.
    pub(super) fn disk_full_cover(
        &mut self,
        auth: &AuthView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        let entry = window.use_keyed_state("disk-full-cover-focus-entry", cx, |_, _| {
            DiskCoverFocusEntry::Fresh
        });
        if !self.shows_disk_screen() {
            if *entry.read(cx) != DiskCoverFocusEntry::Fresh {
                entry.update(cx, |stage, _| *stage = DiskCoverFocusEntry::Fresh);
            }
            return None;
        }
        if *entry.read(cx) == DiskCoverFocusEntry::Fresh {
            entry.update(cx, |stage, _| *stage = DiskCoverFocusEntry::Entered);
            let cover_focus = self.disk.cover_focus.clone();
            // window-scope: main-window disk cover focus handle belongs to this native window, not swapped QuillApp state.
            window.defer(cx, move |window, cx| {
                if !cover_focus.contains_focused(window, cx) {
                    window.focus(&cover_focus, cx);
                }
            });
        }
        let title = self.disk_full_view().map_or(auth.title, |view| view.title);
        Some(
            gpui_kit::div()
                .id("disk-full-cover")
                .role(Role::AlertDialog)
                .aria_label(title)
                .a11y_modal()
                .debug_selector(|| "disk-full-cover".to_string())
                .absolute()
                .top(cx.theme().title_bar_height)
                .left_0()
                .right_0()
                .bottom_0()
                .occlude()
                .bg(cx.theme().background)
                .child(self.onboarding(auth, false, false, false, false, cx))
                .focus_trap("disk-full-cover-trap", &self.disk.cover_focus)
                .into_any_element(),
        )
    }

    pub(super) fn disk_full_view(&self) -> Option<AuthView> {
        if !self.shows_disk_screen() {
            return None;
        }
        if self.disk.seen.unwritable {
            return Some(AuthView {
                title: tr(keys::Q_DISK_UNWRITABLE_TITLE),
                body: tr(keys::Q_DISK_UNWRITABLE_BODY).to_string(),
                action: AuthAction::ProvideParameters,
                blocking: true,
            });
        }
        let needed = disk_size(self.disk.floors.open);
        let sizes = match self.disk.seen.free {
            Some(free) => tr_with(
                keys::Q_DISK_FULL_SIZES,
                &[("free", &disk_size(free)), ("needed", &needed)],
            ),
            None => tr_with(keys::Q_DISK_FULL_NEEDED, &[("needed", &needed)]),
        };
        Some(AuthView {
            title: tr(keys::Q_DISK_FULL_TITLE),
            body: format!("{}\n\n{sizes}", tr(keys::Q_DISK_FULL_BODY)),
            action: AuthAction::ProvideParameters,
            blocking: true,
        })
    }

    /// On the full-disk screen, a link that shows the account's cached files
    /// in the file manager, so they can be removed there. Quill deletes
    /// nothing itself while TDLib is closed: TDLib keeps their records.
    pub(super) fn disk_full_reveal(&self, cx: &Context<Self>) -> Option<gpui_kit::AnyElement> {
        if !self.shows_disk_screen() || self.disk.seen.unwritable {
            return None;
        }
        let folder = self.account_files()?.cache_folder.clone()?;
        Some(
            Button::new("disk-full-reveal")
                .label(tr(keys::Q_DISK_SHOW_CACHED_FILES))
                .link()
                .small()
                .on_click(cx.listener(move |this, _, _, cx| this.reveal_in_folder(&folder, cx)))
                .into_any_element(),
        )
    }

    /// The low-disk bar laid over the top of a call or voice chat window,
    /// `top` below its edge (clear of the window controls). Every window
    /// shows the bar until space returns, so a user working away from the
    /// main window sees it too.
    pub(in crate::ui) fn disk_low_overlay(
        &self,
        top: gpui_kit::Pixels,
        cx: &Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        let bar = self.disk_low_banner(cx)?;
        Some(
            gpui_kit::div()
                .absolute()
                .top(top)
                .left_0()
                .right_0()
                .child(bar)
                .into_any_element(),
        )
    }

    /// The kit's banner has no action slot, so the row around it carries the
    /// tint and the button. Drawn in every window (`disk_low_overlay`); the
    /// button opens the storage list in the main window and brings it up.
    pub(in crate::ui) fn disk_low_banner(
        &self,
        cx: &Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        let held = self.disk.is_full() && self.disk.held_for_call();
        let low = self.disk.stage.state() == DiskState::Low && !self.shows_disk_screen();
        (low || held).then(|| {
            let message = if held {
                tr(keys::Q_DISK_FULL_IN_CALL)
            } else {
                tr(keys::Q_DISK_ALMOST_FULL)
            };
            let settings_can_show = self.pane_mode() != PaneMode::Connecting;
            h_flex()
                .w_full()
                .flex_none()
                .pr_4()
                .bg(cx.theme().warning.opacity(0.1))
                .border_b_1()
                .border_color(cx.theme().border)
                .child(
                    Alert::warning("disk-low", message)
                        .text_color(cx.theme().foreground)
                        .banner()
                        .flex_1()
                        .min_w_0()
                        .bg(transparent_black())
                        .border_0(),
                )
                .when(settings_can_show, |this| {
                    this.child(
                        Button::new("disk-low-storage")
                            .label(tr(keys::SETTINGS_MANAGE_LOCAL_STORAGE))
                            .outline()
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_local_storage(cx);
                                this.bring_main_window_forward(cx);
                            })),
                    )
                })
                .into_any_element()
        })
    }
}

/// The system notification for the full-disk screen.
pub(super) fn full_disk_notice(unwritable: bool) -> quill::notify::OsNotification {
    let (title, body) = if unwritable {
        (
            keys::Q_DISK_UNWRITABLE_TITLE,
            keys::Q_DISK_UNWRITABLE_NOTICE,
        )
    } else {
        (keys::Q_DISK_FULL_TITLE, keys::Q_DISK_FULL_NOTICE)
    };
    quill::notify::OsNotification::about_app(tr(title).to_string(), tr(body).to_string())
}

fn disk_size(bytes: u64) -> String {
    format_bytes(i64::try_from(bytes).unwrap_or(i64::MAX))
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "disk_state_tests.rs"]
mod tests;
