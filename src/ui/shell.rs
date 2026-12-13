//! QuillShell, the dialog registry (DialogKind, `register_dialogs!`), and kit-dialog sync.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::chat_window::{Shown, ShownDialog};
use gpui_kit::component::dialog::{Dialog, DialogContent};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::ids::ChatId;
use quill::lang::{keys, tr};
// kit Phase 2 (redo): dialog/notification shell.
// Thin view between the kit [`Root`] and [`QuillApp`] that mounts the
// kit-managed dialog and notification layers.
//
// Why a shell: `window.open_dialog` builders read live [`QuillApp`]
// state through `Entity<QuillApp>`, which panics while `QuillApp` is
// leased — and `QuillApp` is leased for the whole of its own `render`.
// Building the layers here keeps every builder outside that lease.
// Re-render chaining needs no manual observe: `cx.notify()` on the app
// marks ancestor views (this shell) dirty, so the layers rebuild on
// every app notify and dialog content stays live.

/// kit Phase 2 (redo): every dialog migrated to `window.open_dialog`.
/// The shell's sync opens/closes the kit dialog to match the app-side
/// open flag; the flag remains the single source of truth so trigger
/// sites are untouched.
///
/// A kind is a name, not a closed enum: each dialog module declares its
/// own kinds with [`register_dialogs!`], which adds an associated const
/// (`DialogKind::Settings`, ...) and submits a [`DialogSpec`]. Two kinds
/// with the same name are a compile error (duplicate associated const).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct DialogKind(&'static str);

impl DialogKind {
    /// Only [`register_dialogs!`] should call this.
    pub(crate) const fn named(name: &'static str) -> Self {
        Self(name)
    }
}

impl std::fmt::Debug for DialogKind {
    // Same output as the old `#[derive(Debug)]` enum: just the name.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

/// Builder for one dialog kind: `(app, shell, dialog, cx) -> dialog`.
/// Runs during the shell's render (the app is not leased there), so
/// `app.update`/`app.read` are safe inside.
pub type DialogBuilder = fn(&Entity<QuillApp>, &Entity<QuillShell>, Dialog, &mut App) -> Dialog;

/// Clears one dialog's app-side open flag the way its own close does (the
/// clear its builder hands `QuillShell::on_close_kind`).
pub type DialogClose = fn(&mut QuillApp, &mut Window, &mut Context<QuillApp>);

/// One dialog the shell can show, collected at link time.
pub(crate) struct DialogSpec {
    kind: DialogKind,
    /// Lower wins: when several open flags are set at once, the spec
    /// with the smallest priority is the one shown. Every priority must
    /// be unique (checked by a test).
    priority: u32,
    /// The app-side open flag. The passcode lock is checked by the shell,
    /// not here.
    is_open: fn(&QuillApp) -> bool,
    build: DialogBuilder,
    /// How the shell closes the dialog without the kit, as its own Cancel
    /// does: when the chat window that shows it closes (`dialog_hosts`),
    /// and for a dialog agents never use (`agent_driver_surface::HARD_DIALOGS`)
    /// when an agent's step opened it, before it shows. An account switch
    /// needs none: a flag held by the account's UI (`ui/on_screen.rs`) is
    /// gone with it, one read from the session is the next account's own.
    close: Option<DialogClose>,
    /// The open flag lives in the window's own state, swapped in with its
    /// slot (`chat_window::dialog_hosts`): each window shows its own.
    /// Without it the flag is the account's and the box shows in the one
    /// window that asked for it (`QuillApp::open_box`).
    per_window: bool,
}

impl DialogSpec {
    pub(crate) const fn new(
        priority: u32,
        is_open: fn(&QuillApp) -> bool,
        build: DialogBuilder,
    ) -> Self {
        Self {
            // Filled in by `register_dialogs!` from the entry's name.
            kind: DialogKind::named(""),
            priority,
            is_open,
            build,
            close: None,
            per_window: false,
        }
    }

    /// The open flag is read from the window's own state (`chat_ui`,
    /// `message_ui`, `composer_ui`, `pickers`, `viewer`, `share`): each
    /// window shows its own box of this kind. `scripts/dialog_hosts.py`
    /// checks that this matches what the flag reads.
    pub(crate) const fn per_window(self) -> Self {
        Self {
            per_window: true,
            ..self
        }
    }

    /// The dialog's own close ([`DialogClose`]), run by the agent block.
    pub(crate) const fn close(self, close: DialogClose) -> Self {
        Self {
            close: Some(close),
            ..self
        }
    }

    /// Only [`register_dialogs!`] should call this.
    pub(crate) const fn kind(self, kind: DialogKind) -> Self {
        Self { kind, ..self }
    }
}

inventory::collect!(DialogSpec);

/// Declare one or more dialogs next to their builders. Each entry names
/// the kind (it becomes `DialogKind::<Name>`) and gives its spec:
///
/// ```ignore
/// crate::ui::shell::register_dialogs! {
///     /// Doc comment for `DialogKind::Example`.
///     Example => DialogSpec::new(
///         4150,
///         |app| app.example_dialog.is_some(),
///         QuillApp::build_example_dialog,
///     )
///     .close(|app, _, cx| app.close_example_dialog(cx)),
/// }
/// ```
///
/// `DialogSpec` is in scope inside the macro, so callers need no import.
/// See docs/decisions/codex-refactor-2.md for picking a priority.
macro_rules! register_dialogs {
    ($(
        $(#[$meta:meta])*
        $kind:ident => $spec:expr
    ),+ $(,)?) => {
        $(
            impl $crate::ui::shell::DialogKind {
                $(#[$meta])*
                #[allow(non_upper_case_globals)]
                pub const $kind: Self = Self::named(stringify!($kind));
            }
            ::inventory::submit! {{
                use $crate::ui::shell::DialogSpec;
                $spec.kind($crate::ui::shell::DialogKind::$kind)
            }}
        )+
    };
}
pub(crate) use register_dialogs;

/// Every registered dialog, sorted by priority (highest priority first).
fn registry() -> &'static [&'static DialogSpec] {
    static SORTED: std::sync::OnceLock<Vec<&'static DialogSpec>> = std::sync::OnceLock::new();
    SORTED.get_or_init(|| {
        let mut all: Vec<_> = inventory::iter::<DialogSpec>.into_iter().collect();
        all.sort_by_key(|spec| spec.priority);
        all
    })
}

pub struct QuillShell {
    pub(super) app: Entity<QuillApp>,
    /// The kit dialog is modal: this window shows at most one at a time.
    /// The app's closers move the same cell (`MainWindow::shown_dialogs`).
    pub(crate) open_dialog: ShownDialog,
}

impl QuillShell {
    pub fn new(app: Entity<QuillApp>) -> Self {
        Self {
            app,
            open_dialog: ShownDialog::default(),
        }
    }

    /// The app-side open flag for one dialog kind. Stays in sync with
    /// the render-time overlay conditions the hand-rolled dialogs used.
    fn dialog_is_open(app: &QuillApp, kind: DialogKind) -> bool {
        // The lock screen covers everything: no dialog stays above it.
        if app.account.passcode.is_locked() {
            return false;
        }
        registry()
            .iter()
            .find(|r| r.kind == kind)
            .is_some_and(|r| (r.is_open)(app))
    }

    /// The open dialog that wins by priority (first open flag in
    /// registry order), or `None` when none is open or the app is locked.
    fn first_open(app: &QuillApp) -> Option<&'static DialogSpec> {
        if app.account.passcode.is_locked() {
            return None;
        }
        registry().iter().find(|r| (r.is_open)(app)).copied()
    }

    /// The name of the kit dialog that shows now (`register_dialogs!`
    /// name), for the agent UI driver's surface.
    pub(super) fn open_dialog_name(app: &QuillApp) -> Option<&'static str> {
        Self::first_open(app).map(|spec| spec.kind.0)
    }

    /// Every registered dialog's name.
    #[cfg(test)]
    pub(super) fn dialog_names() -> Vec<&'static str> {
        registry().iter().map(|spec| spec.kind.0).collect()
    }

    /// The registered dialogs with a close of their own ([`DialogSpec::close`]).
    #[cfg(test)]
    pub(super) fn closable_dialog_names() -> Vec<&'static str> {
        registry()
            .iter()
            .filter(|spec| spec.close.is_some())
            .map(|spec| spec.kind.0)
            .collect()
    }

    /// The names of every dialog whose open flag is set, shown or not.
    pub(super) fn open_dialog_names(app: &QuillApp) -> Vec<&'static str> {
        registry()
            .iter()
            .filter(|spec| (spec.is_open)(app))
            .map(|spec| spec.kind.0)
            .collect()
    }

    /// Close what an agent's step opened that agents never use
    /// (`agent_driver_surface::block_opened_by_agent`), each dialog with its
    /// own close, before the winner is picked: it never shows.
    fn close_blocked_dialogs(
        app: &Entity<QuillApp>,
        host: Option<ChatId>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let blocked =
            super::agent_driver_surface::take_blocked_closing_layers(app, host, window, cx);
        for name in blocked {
            let Some(spec) = registry().iter().find(|spec| spec.kind.0 == name) else {
                continue;
            };
            let Some(close) = spec.close else {
                continue;
            };
            // A close that steps back (a stacked market page) runs again
            // until the flag is clear.
            for _ in 0..8 {
                if !(spec.is_open)(app.read(cx)) {
                    break;
                }
                app.update(cx, |app, cx| close(app, window, cx));
            }
        }
    }

    /// Whether `kind`'s open flag is the window's own (`DialogSpec::per_window`).
    pub(super) fn is_per_window(kind: DialogKind) -> bool {
        registry()
            .iter()
            .find(|spec| spec.kind == kind)
            .is_some_and(|spec| spec.per_window)
    }

    /// Whether `kind`'s flag is set, with the state in place now.
    fn flag_open(app: &QuillApp, kind: DialogKind) -> bool {
        registry()
            .iter()
            .find(|spec| spec.kind == kind)
            .is_some_and(|spec| (spec.is_open)(app))
    }

    /// Close the session-wide boxes of a chat window that went without
    /// running their close (`dialog_hosts`), each with its own close, so
    /// none moves to the main window. One with no close is free and shows
    /// in the window of the last press.
    fn close_left_dialogs(app: &Entity<QuillApp>, window: &mut Window, cx: &mut App) {
        let left = app.update(cx, |app, _| app.windows.take_left_dialogs());
        for kind in left {
            let Some(spec) = registry().iter().find(|spec| spec.kind == kind) else {
                continue;
            };
            Self::run_close(spec, app, window, cx);
        }
    }

    /// Run `spec`'s own close until its flag is clear: a close that steps
    /// back (a stacked page) runs again.
    fn run_close(spec: &DialogSpec, app: &Entity<QuillApp>, window: &mut Window, cx: &mut App) {
        let Some(close) = spec.close else {
            return;
        };
        for _ in 0..8 {
            if !(spec.is_open)(app.read(cx)) {
                break;
            }
            app.update(cx, |app, cx| close(app, window, cx));
        }
    }

    /// Keep this window's kit dialog in sync with the app-side open flags.
    /// The kit dialog is modal, so at most one flag wins in a window, by
    /// registry priority, among the boxes the window may show. A flag cleared without a kit close (e.g. an action
    /// button that only clears state) closes the kit dialog on the next
    /// render; a flag set while another dialog shows closes the old one
    /// first, so dialogs never stack.
    ///
    /// Runs inside the shell's render: the app is not leased here, so
    /// `open_dialog`/`close_dialog` (which lease only `Root`) are safe.
    fn sync_kit_dialogs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_kit_dialogs_in(None, window, cx);
    }

    /// Whether this shell shows a kit dialog now.
    pub(super) fn dialog_open(&self) -> bool {
        self.open_dialog.kind().is_some()
    }

    /// [`Self::sync_kit_dialogs`] for the window `host` (`None`: the main
    /// window, `Some(chat)`: that chat's own window). Each window has its
    /// own kit dialog: a box opens in the window that asked for it, stays
    /// there and closes with it (`chat_window::dialog_hosts`). Runs with the
    /// host window's state in place, so the flags and builders read it.
    pub(super) fn sync_kit_dialogs_in(
        &mut self,
        host: Option<ChatId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app = self.app.clone();
        // The host's state goes in place for the flags and the builders,
        // whatever the last input left there.
        let outer = app.update(cx, |app, _| {
            let outer = app.windows.scope;
            app.set_window_scope(host);
            outer
        });
        self.sync_host_dialogs(host, window, cx);
        app.update(cx, |app, _| app.set_window_scope(outer));
    }

    fn sync_host_dialogs(
        &mut self,
        host: Option<ChatId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app = self.app.clone();
        // Locked, the kit dialogs stay as they are, in the window that
        // shows them: none is drawn (`passcode::lock_layer`), and none
        // opens, closes or moves until the unlock.
        if app.read(cx).account.passcode.is_locked() {
            return;
        }
        let shell = cx.entity();
        Self::close_blocked_dialogs(&app, host, window, cx);
        // A closed window's leftovers are session-wide: the main window's
        // own state is in place for their close.
        if host.is_none() {
            Self::close_left_dialogs(&app, window, cx);
        }
        // The closers of an account switch or an action that finished the
        // dialog move this cell themselves: closing again would take
        // whichever dialog is on top now.
        let window_id = window.window_handle().window_id();
        app.read(cx)
            .main_window
            .shown_dialogs
            .register(window_id, &self.open_dialog);
        // A session-wide box this window showed whose flag is clear (its own
        // close, or the kit's Esc, backdrop or close button) is free again.
        let shown = self.open_dialog.kind();
        app.update(cx, |app, _| {
            for kind in app.windows.dialogs_shown_by(host) {
                if Some(kind) != shown && !Self::flag_open(app, kind) {
                    app.windows.dialog_closed_in(kind, host);
                }
            }
        });
        // An ask is waiting for the answer that sets its flag. Once the
        // requests it was made with have settled and the flag is still
        // clear, that answer is not coming (it failed, was cancelled, or
        // opened nothing): the ask ends here, so a later open of the kind
        // is not pinned to it. A demo stages its answers by hand.
        app.update(cx, |app, _| {
            // An ask made since the last sync reads its requests now: the
            // code that asked has run, so its own request is out.
            if app.windows.has_unread_asks()
                && let Some(live) = app.live.as_ref()
            {
                let pending = live.driver.session.requests.pending_ids();
                app.windows.read_ask_waits(&pending);
            }
            for (kind, waits) in app.windows.asked_dialogs() {
                let settled = app.live.as_ref().is_some_and(|live| {
                    waits.settled(|id| live.driver.session.requests.get(id).is_some())
                });
                if settled && !Self::flag_open(app, kind) {
                    app.windows.dialog_ask_expired(kind);
                }
            }
        });
        // The open box that wins by priority among those this window may
        // show (`ChatWindows::dialog_may_show_in`): its own per-window
        // flags, and the session-wide boxes that asked for it.
        let winner = {
            let app = app.read(cx);
            registry()
                .iter()
                .find(|spec| app.windows.dialog_may_show_in(spec.kind, host) && (spec.is_open)(app))
                .copied()
        };
        // The box shows here: an ask asked again while shown stays here.
        if let Some(spec) = winner {
            let kind = spec.kind;
            app.update(cx, |app, _| app.windows.dialog_opened_in(kind, host));
        }
        let first_open = winner.map(|spec| spec.kind);
        if self.open_dialog.kind() != first_open {
            // Close the currently shown dialog (if any) before opening
            // the next one, so a transition (e.g. folder manager ->
            // editor) never stacks two kit dialogs.
            if let Some((shown, id)) = self.open_dialog.kind_and_id() {
                window.close_dialog_by_id(id, cx);
                app.update(cx, |app, _| {
                    if !Self::flag_open(app, shown) {
                        app.windows.dialog_closed_in(shown, host);
                        app.drop_bans_over(shown.0);
                    }
                });
            }
            if let Some(spec) = winner {
                // If this modal opened from a context menu, restore the durable
                // pre-menu focus owner so the kit dialog returns there on close.
                app.update(cx, |app, cx| {
                    app.restore_pre_menu_focus_for_modal(window, cx);
                });
                let build = spec.build;
                let app_c = app.clone();
                let shell_c = shell.clone();
                let id = window.open_dialog(cx, move |dialog, window, cx| {
                    // The kit's dialog layer builds after the host's render
                    // restored the scope: the host's state goes in place
                    // again for the builder.
                    let outer = app_c.update(cx, |app, _| {
                        let outer = app.windows.scope;
                        app.set_window_scope(host);
                        outer
                    });
                    // The kit binds Enter to Confirm (which closes the dialog);
                    // the hand-rolled dialogs had no dialog-level Enter behavior,
                    // so keep it disabled. A builder that wants Enter-to-confirm
                    // can set its own `on_ok`, which overrides this default.
                    let dialog = build(&app_c, &shell_c, dialog.on_ok(|_, _, _| false), cx)
                        .max_w((window.viewport_size().width - px(48.)).max(px(240.)))
                        .max_h((window.viewport_size().height - px(48.)).max(px(120.)));
                    // Every dialog's pictures go through the main window's
                    // bounded image cache, so closing one lets them go.
                    let dialog = super::dialog_image_cache::cover(dialog, app_c.read(cx), window);
                    app_c.update(cx, |app, _| app.set_window_scope(outer));
                    dialog
                });
                self.open_dialog.set(Shown::Open(spec.kind, id));
            } else {
                self.open_dialog.set(Shown::None);
            }
        }
    }

    /// Shared `Dialog::on_close` for every migrated dialog: the kit
    /// already closed the dialog (Esc / backdrop / ✕), so this clears
    /// the app-side open flag and drops the tracked kind — it must NOT
    /// call `close_dialog` again.
    pub(crate) fn on_close_kind(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        kind: DialogKind,
        clear: impl Fn(&mut QuillApp, &mut Window, &mut Context<QuillApp>) + Clone + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + Clone + 'static {
        let app = app.clone();
        let shell = shell.clone();
        move |_, window, cx: &mut App| {
            app.update(cx, |this, cx| {
                clear(this, window, cx);
                this.drop_bans_over(kind.0);
            });
            shell.read(cx).open_dialog.close_kind(kind);
        }
    }
}

impl Render for QuillShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_kit_dialogs(window, cx);
        div()
            .size_full()
            .child(self.app.clone())
            .when(self.open_dialog.kind().is_some(), |this| {
                // Kit dialog contents paint at priority 10. Occlude the app immediately below them.
                this.child(
                    deferred(
                        anchored().position(point(px(0.), px(0.))).child(
                            div()
                                .id("dialog-hit-test-barrier")
                                .w(window.viewport_size().width)
                                .h(window.viewport_size().height)
                                .occlude(),
                        ),
                    )
                    .with_priority(9),
                )
            })
    }
}

impl QuillApp {
    /// Slice CL2: the archive auto-settings dialog — the three
    /// schema-backed toggles (schema 1.8.67, line 3512), with TGX's
    /// labels (`SettingsArchiveChatListController`). TGX's fourth
    /// "archive as folder" appearance toggle is a client-side display
    /// preference and stays out of scope.
    /// kit Phase 2 (redo): explicit in-dialog actions (Cancel, Close,
    /// successful submits) must close the kit dialog immediately rather
    /// than waiting for the shell sync. The kit's `close_dialog` does not
    /// run `on_close`, so the action itself clears the app-side open flag
    /// first; this closes the kit dialog only when the flag is actually
    /// cleared — validation failures and non-closing actions keep the
    /// dialog open. While locked nothing closes here: every flag reads
    /// closed then, so the window's top box would close under a flag still
    /// set, and the shell, which does not sync under the lock, would never
    /// rebuild it. Its sync after the unlock closes what is done.
    pub(crate) fn close_kit_dialog_if_done(
        &self,
        kind: DialogKind,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.refused_while_locked() {
            return;
        }
        if !QuillShell::dialog_is_open(self, kind)
            && let Some(id) = self
                .main_window
                .shown_dialogs
                .take_kind(window.window_handle().window_id(), kind)
        {
            window.close_dialog_by_id(id, cx);
        }
    }

    /// A kit dialog is open (its app-side flag is set).
    pub(super) fn kit_dialog_open(&self) -> bool {
        QuillShell::first_open(self).is_some()
    }

    /// The chat window `chat` is closing, with `window` its own: each box
    /// it has, shown or not, closes with its own close, with the window's
    /// state in place. That is every per-window flag set in its state and
    /// every session-wide box it showed or asked for; nothing of another
    /// window's is touched, and nothing moves (`chat_window::dialog_hosts`).
    pub(super) fn close_window_boxes(
        &mut self,
        chat: ChatId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hosted = self.windows.dialogs_of_window(chat);
        self.in_window_scope(Some(chat), cx, |app, cx| {
            for spec in registry() {
                if !(spec.per_window || hosted.contains(&spec.kind)) {
                    continue;
                }
                let Some(close) = spec.close else {
                    continue;
                };
                for _ in 0..8 {
                    if !(spec.is_open)(app) {
                        break;
                    }
                    close(app, window, cx);
                }
            }
        });
    }
}

/// Bound every dialog body to the current window and keep its header/footer visible.
pub(crate) fn scrollable_dialog_content<F>(
    build: F,
) -> impl Fn(DialogContent, &mut Window, &mut App) -> DialogContent
where
    F: Fn(DialogContent, &mut Window, &mut App) -> DialogContent + 'static,
{
    scrollable_dialog_content_tracked(None, build)
}

/// `scrollable_dialog_content` for a body built once per dialog render: the
/// kit's `content` takes an `Fn`, so the element goes in through a `Cell`
/// (no borrow that could panic). A call after the first draws nothing, as
/// the builder runs again with the next render.
pub(crate) fn one_shot_dialog_content(
    body: AnyElement,
) -> impl Fn(DialogContent, &mut Window, &mut App) -> DialogContent {
    let slot = std::rc::Rc::new(std::cell::Cell::new(Some(body)));
    scrollable_dialog_content(move |content, _, _| {
        content.child(slot.take().unwrap_or_else(|| div().into_any_element()))
    })
}

/// `scrollable_dialog_content` whose scroll region is tracked by `scroll`, so
/// a long list in the body can ask for its next page near the end
/// (`ui/scroll_load.rs`).
pub(crate) fn scrollable_dialog_content_tracked<F>(
    scroll: Option<ScrollHandle>,
    build: F,
) -> impl Fn(DialogContent, &mut Window, &mut App) -> DialogContent
where
    F: Fn(DialogContent, &mut Window, &mut App) -> DialogContent + 'static,
{
    move |content, window, cx| {
        let available = (window.viewport_size().height - px(180.)).max(px(80.));
        let body = build(DialogContent::new(), window, cx);
        // A hairline under the scroll region and a little padding above it
        // make the end of the visible area a deliberate boundary, so
        // content that continues below reads as scrolled, not cut off.
        let border = cx.theme().border;
        content.min_h_0().child(
            div()
                .id("dialog-body-scroll")
                .role(Role::ScrollView)
                .aria_label(tr(keys::Q_MISC_DIALOG_CONTENT))
                .w_full()
                .max_h(available)
                .overflow_y_scroll()
                .when_some(scroll.as_ref(), |region, handle| {
                    region.track_scroll(handle)
                })
                .pb_2()
                .border_b_1()
                .border_color(border)
                .child(body),
        )
    }
}

/// A dialog's title, for `Dialog::title`. The kit names the dialog after a
/// plain-text title, so a screen reader announces the name when the dialog
/// opens; a title built from elements leaves the dialog unnamed.
pub(crate) fn dialog_title(title: impl Into<SharedString>) -> SharedString {
    title.into()
}

/// A dialog's title inside a header the dialog composes itself (a back
/// button, a step name). Plain GPUI text does not become an accessible name,
/// so the heading carries the text as its label.
pub(crate) fn dialog_heading(title: impl Into<SharedString>) -> Stateful<Div> {
    let title = title.into();
    div()
        .id("quill-dialog-title")
        .role(Role::Heading)
        .aria_level(1)
        .aria_label(title.clone())
        .child(title)
}

#[cfg(test)]
mod tests {
    // Not a glob: `gpui_kit::*` would shadow the built-in `#[test]`.
    use super::{DialogKind, registry};

    /// The `KINDS` priority list as it stood before dialogs registered
    /// themselves (docs/decisions/codex-refactor-2.md). Frozen: new
    /// dialogs do not go here, they only need a free priority number.
    const LEGACY_ORDER: &[DialogKind] = &[
        DialogKind::AccountNotice,
        DialogKind::Passcode,
        DialogKind::Scheduled,
        DialogKind::GroupCallStart,
        DialogKind::ArchiveSettings,
        DialogKind::Websites,
        DialogKind::TwoFa,
        DialogKind::CallConfirm,
        DialogKind::CallSwap,
        DialogKind::FolderLimit,
        DialogKind::ArchiveHint,
        DialogKind::ChatExport,
        DialogKind::ClearCalls,
        DialogKind::FolderEditor,
        DialogKind::FolderDelete,
        DialogKind::FolderShare,
        DialogKind::FolderInvite,
        DialogKind::ChatLook,
        DialogKind::FolderNewChats,
        DialogKind::CallbackPassword,
        DialogKind::LoginUrlConfirm,
        DialogKind::RequestShare,
        DialogKind::DeepLinkInfo,
        DialogKind::DeepLinkInvite,
        DialogKind::DeepLinkShare,
        DialogKind::ProxyEdit,
        DialogKind::ProxyLink,
        DialogKind::OpenLink,
        DialogKind::FileOpenConfirm,
        DialogKind::PaymentForm,
        DialogKind::PaymentReceipt,
        DialogKind::Subscriptions,
        DialogKind::Stars,
        DialogKind::ReceivedGifts,
        DialogKind::PremiumFeatures,
        DialogKind::Marketplace,
        DialogKind::Restrict,
        DialogKind::Member,
        DialogKind::Permissions,
        DialogKind::Username,
        DialogKind::Ownership,
        DialogKind::GroupConfirm,
        DialogKind::GroupSettings,
        DialogKind::ArchivedStickers,
        DialogKind::EmojiSets,
        DialogKind::ForumManage,
        DialogKind::SavedTagName,
        DialogKind::FactCheck,
        // Moved here (5450) so the photo crop and video editor show over it.
        DialogKind::CreateChat,
        DialogKind::PollVoters,
        DialogKind::MessageReport,
        DialogKind::StickerSet,
        DialogKind::Welcome,
        DialogKind::ImportContacts,
        DialogKind::EditProfile,
        DialogKind::ProfilePanel,
        DialogKind::AddContact,
        DialogKind::BlockBar,
        DialogKind::JoinRequests,
        DialogKind::Translate,
        DialogKind::AccountLifecycle,
        DialogKind::CommunityCreate,
        DialogKind::CommunityHub,
        DialogKind::Accounts,
        DialogKind::JumpToDate,
    ];

    #[test]
    fn registry_keeps_the_legacy_kinds_order() {
        // Every legacy kind is registered, and relative to each other they
        // keep the old order exactly. Dialogs added later may sit anywhere.
        let order: Vec<DialogKind> = registry()
            .iter()
            .map(|spec| spec.kind)
            .filter(|kind| LEGACY_ORDER.contains(kind))
            .collect();
        assert_eq!(order, LEGACY_ORDER);
    }

    #[test]
    fn the_photo_crop_and_video_editor_show_over_every_photo_owner() {
        // A dialog that hands a picked photo to the crop or video editor
        // must rank after them, or the editor never shows and the photo
        // is dropped (New Group did, before 5450).
        let priority = |kind: DialogKind| {
            registry()
                .iter()
                .find(|spec| spec.kind == kind)
                .map(|spec| spec.priority)
        };
        let editors = [DialogKind::ProfilePhotoCrop, DialogKind::VideoEditor].map(priority);
        for owner in [
            DialogKind::CreateChat,
            DialogKind::GroupEditBox,
            DialogKind::EditProfile,
            // The send box: its tiles open the video editor.
            DialogKind::SendBox,
        ] {
            for editor in editors {
                assert!(
                    priority(owner) > editor,
                    "{owner:?} outranks a photo editor"
                );
            }
        }
    }

    #[test]
    fn dialog_priorities_and_names_are_unique() {
        let all = registry();
        for pair in all.windows(2) {
            assert!(
                pair[0].priority < pair[1].priority,
                "{:?} and {:?} share priority {}",
                pair[0].kind,
                pair[1].kind,
                pair[0].priority
            );
        }
        let mut names: Vec<&str> = all.iter().map(|r| r.kind.0).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), all.len());
    }
}
