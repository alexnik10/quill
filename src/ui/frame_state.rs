//! Window and per-frame bookkeeping: animation demand, focus restore.
#![deny(clippy::indexing_slicing)]

use super::*;
use gpui_kit::*;
use std::path::PathBuf;

/// The wait before the window's place is written. It ends when it fires
/// (the task says `Idle` again), or when its window is gone: dropping the
/// task cancels the wait, so the next move can schedule a new one.
#[derive(Default)]
pub(crate) enum StateSaveTimer {
    #[default]
    Idle,
    Scheduled {
        _timer: Task<()>,
    },
}

pub(crate) struct FrameUi {
    /// Highest frame rate animated content asked for since the last
    /// clock tick (0: nothing animated rendered); see `frame_clock`.
    pub(super) animation_demand: std::cell::Cell<u32>,
    /// What asked for the next tick: cached slices by entity id, `None`
    /// for `QuillApp` itself (see `frame_clock`).
    pub(super) animation_targets: std::cell::RefCell<std::collections::HashSet<Option<EntityId>>>,
    /// The next tick's targets that need no draw while nothing they show
    /// changes (`request_app_tick_unless`).
    pub(super) still_ticks:
        std::cell::RefCell<std::collections::HashMap<EntityId, super::frame_clock::StillTick>>,
    pub(super) window_views: std::cell::RefCell<std::collections::HashSet<EntityId>>,
    /// The next tick serves media playing with sound (allowed while the
    /// window is inactive).
    pub(super) animation_sound: std::cell::Cell<bool>,
    /// A window view asked while its own window was active (the voice chat
    /// window while no main or chat window is): the next tick moves the
    /// window views alone.
    pub(super) own_window_tick: std::cell::Cell<bool>,
    /// Whether a Quill window is active, the main one or a chat window
    /// (`QuillApp::follow_windows`): like tdesktop (`isGifPausedAtLeastFor`
    /// → `!widget()->isActive()`), animated stickers and emoji hold still
    /// while none is. One cell: `frame_clock::AppGate` holds this same
    /// cell for the readers that only have a window (the clips' frame
    /// requests), so the two cannot differ.
    pub(super) window_active: std::rc::Rc<std::cell::Cell<bool>>,
    /// Whether the main window itself is active, as of its last activation
    /// change or render.
    pub(super) main_active: std::cell::Cell<bool>,
    /// The active chat window hid the main window whole at its last
    /// render: the main window's own content asks for no ticks, as behind
    /// another app (`chat_window::cover`).
    pub(super) main_covered: std::cell::Cell<bool>,
    /// Whether what is being built now sits behind the window's viewer
    /// (`media_viewer::cover`).
    pub(super) building: std::cell::Cell<super::media_viewer::Stacking>,
    /// The title last handed to the platform window (`window_chrome`).
    pub(super) window_title_shown: std::cell::RefCell<String>,
    /// Unread badge memo for the title (`tray::badge_cache`).
    pub(super) title_badge: std::cell::RefCell<quill::tray::badge_cache::BadgeCache>,
    /// `media_display_roots`, computed once per frame (rows ask for it
    /// one by one, and it touches the file system).
    pub(super) media_roots_frame: std::cell::Cell<Option<std::rc::Rc<[PathBuf]>>>,
    /// The main window's last frame `QuillApp::main_frame_starts` ran for.
    pub(super) frame_started: std::cell::Cell<u64>,
    /// When the app started, on the executor's clock.
    pub(super) started: quill::clock::Instant,
    /// The chat or call window's view being drawn: animated content asks
    /// ticks for it, not for the app. Not `windows.scope`, which input in a
    /// chat window leaves in place for any window to draw under.
    pub(super) tick_view: std::cell::Cell<Option<EntityId>>,
    /// The frame clock's loop, one beat per task: it holds the task of the
    /// beat that will run next, and each beat hands the next one to this
    /// cell (or leaves `Stopped` when the clock stops, or the app goes and
    /// drops it), so a stopped clock can never read as running.
    pub(super) frame_clock: std::cell::Cell<ClockLoop>,
    /// The main window's display and frame lead, for the frame clock's
    /// content grid (`frame_clock::ClockTiming`).
    pub(super) clock_timing: std::cell::Cell<Option<super::frame_clock::ClockTiming>>,
    /// The main window's refresh period as its display reports it, as of
    /// its last frame (`QuillApp::note_frame_timing`).
    pub(super) main_refresh: std::cell::Cell<Option<std::time::Duration>>,
    /// What the main window's animation layers drew since their ticks
    /// (`QuillApp::note_layer_drawn`).
    pub(super) layers_drawn: std::cell::RefCell<super::layer_draws::LayerDraws>,
    /// History motion: new-message reveal and selection-mode fades. The
    /// window's in place: a chat window swaps in its own (`slot`).
    pub(super) motion: super::motion::MotionState,
    /// Chat list column width (drag its right edge; double-click resets).
    pub(super) sidebar_width: Pixels,
    /// Whether the chat list is the column of pictures, and the glide
    /// between the two widths.
    pub(super) list_column: super::chat_list::pictures::ListColumn,
    /// Forum topic column width, dragged and reset like the chat list's.
    pub(super) forum_width: Pixels,
    /// Whether the chat list column is hidden, and its slide and peek.
    pub(super) sidebar: super::sidebar_reveal::SidebarReveal,
    /// Dedicated focus-trap handle for the held sidebar drawer
    /// (`DismissLayer::focus_trap`), distinct from `focus_sidebar` so the same
    /// handle is never tracked twice in one frame.
    pub(in crate::ui) focus_drawer: FocusHandle,
    /// The side panel column's slide (`panel_reveal`).
    pub(super) panels: super::panel_reveal::PanelReveal,
    /// Surfaces that come and go with their state (`surface_reveal`), of
    /// the window in place: a chat window swaps in its own (`slot`).
    pub(super) surfaces: super::surface_reveal::Surfaces,
    /// The main window's content width as last drawn (`shell_layout`).
    pub(super) main_width: Pixels,
    /// The debounced `window_state.json` save: the timer that fires it,
    /// held here so a window that goes first takes it along.
    pub(super) window_state_save: StateSaveTimer,
    /// Whether the main window is currently excluded from screen capture.
    pub(super) capture_blocked: bool,
    /// The "screenshots can't be blocked here" note was dismissed (Linux).
    pub(super) capture_notice_dismissed: bool,
    /// The focus hand-off of the window in place's context menus and
    /// layers: a chat window swaps in its own (`slot`).
    pub(super) menu: super::context_menu_keys::MenuFocus,
    /// The one timer behind the debounced draft save (`draft_timer.rs`).
    /// App-wide like the driver's pending draft it commits: a chat
    /// window's state swapped in when it fires must not hide it.
    pub(super) draft_timer: super::draft_timer::DraftTimer,
    /// Where the main window's keyboard goes when what had it is gone
    /// (`keyboard_home.rs`).
    pub(super) keyboard: super::keyboard_home::KeyboardHome,
}

/// Whether the frame clock's loop is going; the stage owns the task of the
/// beat that runs next.
pub(super) enum ClockLoop {
    Stopped,
    Running { _task: gpui_kit::Task<()> },
}

impl ClockLoop {
    pub(super) fn is_running(&self) -> bool {
        matches!(self, ClockLoop::Running { .. })
    }
}

impl FrameUi {
    /// Whether the frame clock's loop is going. The loop sits in a `Cell`
    /// (no borrow to hold), so reading it takes the value out and puts it
    /// back.
    pub(super) fn clock_running(&self) -> bool {
        let clock = self.frame_clock.replace(ClockLoop::Stopped);
        let running = clock.is_running();
        self.frame_clock.set(clock);
        running
    }

    /// A new OS window took the main window's place (a lost GPU): what was
    /// handed to the old one went with it, so the next render hands it
    /// over again. Every per-native-window cache resets here.
    pub(super) fn forget_native_window(&mut self) {
        self.window_title_shown.get_mut().clear();
        self.keyboard.forget_window();
        self.capture_blocked = false;
        // The timer ran in the window that is gone; the next move asks again.
        self.window_state_save = StateSaveTimer::Idle;
    }

    pub(super) fn new(cx: &mut Context<QuillApp>) -> Self {
        let stored = quill::settings::load_window_state();
        // Tests share one state file, and the chat list another left narrow
        // (or at its smallest) would change every row and header of this
        // one: each starts with the default list, and one that wants the
        // saved list restores it.
        #[cfg(test)]
        let stored = stored.map(|state| quill::settings::WindowState {
            sidebar_width: quill::settings::DEFAULT_SIDEBAR_WIDTH,
            sidebar_narrow: false,
            ..state
        });
        let mut frame = Self {
            animation_demand: Default::default(),
            animation_targets: Default::default(),
            still_ticks: Default::default(),
            window_views: Default::default(),
            animation_sound: Default::default(),
            own_window_tick: Default::default(),
            window_active: std::rc::Rc::new(std::cell::Cell::new(true)),
            main_active: std::cell::Cell::new(true),
            main_covered: Default::default(),
            building: Default::default(),
            window_title_shown: Default::default(),
            title_badge: Default::default(),
            media_roots_frame: Default::default(),
            frame_started: Default::default(),
            started: cx.background_executor().now(),
            tick_view: Default::default(),
            frame_clock: std::cell::Cell::new(ClockLoop::Stopped),
            clock_timing: Default::default(),
            main_refresh: Default::default(),
            layers_drawn: Default::default(),
            motion: Default::default(),
            sidebar_width: px(quill::settings::DEFAULT_SIDEBAR_WIDTH),
            list_column: super::chat_list::pictures::ListColumn::new(Default::default()),
            forum_width: px(quill::settings::DEFAULT_FORUM_WIDTH),
            sidebar: super::sidebar_reveal::SidebarReveal::new(
                stored.is_some_and(|state| state.sidebar_hidden),
                quill::clock::Instant::now(),
            ),
            focus_drawer: cx.focus_handle(),
            panels: super::panel_reveal::PanelReveal::new(quill::clock::Instant::now()),
            surfaces: super::surface_reveal::Surfaces::new(quill::clock::Instant::now()),
            main_width: px(0.),
            window_state_save: StateSaveTimer::Idle,
            capture_blocked: false,
            capture_notice_dismissed: false,
            menu: super::context_menu_keys::MenuFocus::new(cx),
            draft_timer: Default::default(),
            keyboard: super::keyboard_home::KeyboardHome::new(cx),
        };
        frame.restore_columns(stored);
        frame
    }

    /// The column widths as the window was left, else the defaults.
    pub(super) fn restore_columns(&mut self, stored: Option<quill::settings::WindowState>) {
        self.list_column = super::chat_list::pictures::ListColumn::restored(stored);
        self.sidebar_width = px(
            stored.map_or(quill::settings::DEFAULT_SIDEBAR_WIDTH, |state| {
                state.sidebar_width
            }),
        );
        self.forum_width = px(
            stored.map_or(quill::settings::DEFAULT_FORUM_WIDTH, |state| {
                state.forum_width
            }),
        );
    }
}
