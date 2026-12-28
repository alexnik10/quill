//! Interface scale for the whole UI (`parity:appearance-scale`).
//!
//! Telegram Desktop multiplies every style metric by `style::Scale`, so
//! text, avatars, row heights, paddings and icons all grow together. GPUI
//! has no such switch, and Quill's views size most things in fixed `px()`.
//! Instead of rewriting those call sites, Quill wraps GPUI's platform:
//! [`ZoomPlatform`] decorates the OS platform and every window it opens is
//! a [`ZoomWindow`], which tells GPUI the window is `zoom` times denser
//! than the display is and `zoom` times smaller in logical pixels:
//!
//! - `scale_factor()` reports `display scale × zoom`, so GPUI rasterizes
//!   glyphs, SVG icons and images at the real device resolution (sharp at
//!   any scale) and snaps layout to physical pixels;
//! - `content_size()`, `mouse_position()` and every input event position
//!   are divided by `zoom`, so layout and hit testing work in the zoomed
//!   coordinate space;
//! - geometry GPUI hands back to the OS (window resize, the Linux client
//!   inset and input region, the window menu position, the IME caret,
//!   macOS traffic lights, the minimum window size) is multiplied by
//!   `zoom`.
//!
//! The scene GPUI paints is already in device pixels, so drawing passes
//! straight through. Screen-space geometry (window bounds, displays) is
//! untouched: the window keeps its size on screen and its content scales.
//!
//! The decorator must forward every trait method, including the ones with
//! default bodies (the vendored platforms override some of them, e.g.
//! `frame_waker` for idle frames). `forwards_every_trait_method` checks
//! this against the GPUI source after a GPUI upgrade.
#![deny(clippy::indexing_slicing)]

use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use futures_channel::oneshot;
use gpui_kit::{
    A11yCallbacks, Action, ActivationPolicy, ActivityGuard, AnyWindowHandle, AppLifecyclePhase,
    BackgroundExecutor, Bounds, Capslock, ClipboardItem, ClipboardReadError, CursorStyle,
    Decorations, DispatchEventResult, ExternalDragPayload, ForegroundExecutor, GpuSpecs,
    GraphicalEnvironment, KeybindingKeystroke, Keymap, Menu, MenuItem, Modifiers, OwnedMenu,
    PathPromptOptions, Pixels, Platform, PlatformAtlas, PlatformDisplay, PlatformGestures,
    PlatformInfo, PlatformInput, PlatformInputHandler, PlatformKeyboardLayout,
    PlatformKeyboardMapper, PlatformTextSystem, PlatformWindow, Point, PromptButton, PromptLevel,
    RequestFrameOptions, ResizeEdge, Scene, ScreenCaptureSource, Size, SystemNotification,
    SystemNotificationResponse, SystemWindowTab, Task, TextInputConfiguration,
    TextInputStateChange, ThermalState, WindowAppearance, WindowBackgroundAppearance, WindowBounds,
    WindowButtonLayout, WindowControlArea, WindowControls, WindowDecorations, WindowInsets,
    WindowParams, WindowVisibility, WindowingRequest,
};
use quill::agent::ui_driver::guard;
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};

mod geometry;

pub(crate) use geometry::zoom_input;
use geometry::*;

type AnyResult<T> = gpui_kit::Result<T>;

/// The zoom factor for a stored interface scale percentage.
pub(crate) fn zoom_for_percent(pct: u16) -> f32 {
    f32::from(quill::settings::clamp_interface_scale(pct)) / 100.
}

/// Screenshot demos: `QUILL_DEMO_INTERFACE_SCALE=150` opens the demo at
/// that interface scale (percent, clamped like the setting).
pub(crate) fn demo_interface_scale() -> Option<u16> {
    let pct = std::env::var("QUILL_DEMO_INTERFACE_SCALE")
        .ok()?
        .trim()
        .parse::<u16>()
        .ok()?;
    Some(quill::settings::clamp_interface_scale(pct))
}

mod window_zoom;
use window_zoom::*;

thread_local! {
    /// The zoom new windows open with. GPUI's platform lives on the main
    /// thread, and so does everything here.
    static ZOOM: Cell<f32> = const { Cell::new(1.) };
    /// Every open zoomed window, to re-lay them out when the zoom changes.
    static WINDOWS: RefCell<Vec<Weak<WindowZoom>>> = const { RefCell::new(Vec::new()) };
}

/// The current interface zoom (1.0 = 100%).
pub(crate) fn current_zoom() -> f32 {
    ZOOM.with(Cell::get)
}

/// Set the interface zoom before any window opens (startup).
pub(crate) fn set_initial_zoom(zoom: f32) {
    ZOOM.with(|z| z.set(sanitize(zoom)));
}

/// Change the interface zoom of every open window, live.
///
/// GPUI re-reads the window geometry through the resize callback, which
/// needs the window to be free: call this outside a window update (for
/// example from `App::defer`), or GPUI skips the relayout until the next
/// real resize.
pub(crate) fn set_zoom(zoom: f32) {
    let zoom = sanitize(zoom);
    if (current_zoom() - zoom).abs() < f32::EPSILON {
        return;
    }
    ZOOM.with(|z| z.set(zoom));
    let windows: Vec<Rc<WindowZoom>> = WINDOWS
        .with(|list| {
            let mut list = list.try_borrow_mut().ok()?;
            list.retain(|w| w.strong_count() > 0);
            Some(list.iter().filter_map(Weak::upgrade).collect())
        })
        .unwrap_or_default();
    for window in windows {
        window.zoom.set(zoom);
        window.fire_resize();
    }
}

fn sanitize(zoom: f32) -> f32 {
    if zoom.is_finite() {
        zoom.clamp(0.5, 4.)
    } else {
        1.
    }
}

/// A platform whose windows follow the interface zoom.
pub(crate) struct ZoomPlatform {
    inner: Rc<dyn Platform>,
}

impl ZoomPlatform {
    pub(crate) fn new(inner: Rc<dyn Platform>) -> Self {
        super::platform_cursor::remember(&inner);
        super::startup_failure::watch_gpu_loss(&inner);
        Self { inner }
    }
}

/// A window whose content is drawn `zoom` times larger.
pub(crate) struct ZoomWindow {
    inner: Box<dyn PlatformWindow>,
    state: Rc<WindowZoom>,
}

impl ZoomWindow {
    fn zoom(&self) -> f32 {
        self.state.zoom.get()
    }

    /// Re-apply zoom-dependent native geometry after a zoom change.
    fn sync_native_geometry(&self) {
        let zoom = self.zoom();
        if (self.state.traffic_light_zoom.get() - zoom).abs() < f32::EPSILON {
            return;
        }
        self.state.traffic_light_zoom.set(zoom);
        let traffic_light = self.state.traffic_light.get();
        #[cfg(target_os = "macos")]
        if let Some(position) = traffic_light {
            self.inner
                .set_traffic_light_position(traffic_light_out(position, zoom));
        }
        // Only macOS has traffic lights.
        #[cfg(not(target_os = "macos"))]
        let _ = traffic_light;
    }
}

impl HasWindowHandle for ZoomWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        self.inner.window_handle()
    }
}

impl HasDisplayHandle for ZoomWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        self.inner.display_handle()
    }
}

/// The platform quits on its own too (Windows ending the session, a macOS
/// terminate), and closes the windows as part of it.
fn noting_quit(mut quit: Box<dyn FnMut() -> bool>) -> Box<dyn FnMut() -> bool> {
    Box::new(move || {
        super::startup_failure::note_quit_asked();
        quit()
    })
}

/// A quit request the app refuses never happens, so the quit that was noted
/// when it was asked for is not one any more.
fn noting_refusal(
    mut request: Box<dyn FnMut() -> gpui_kit::QuitAnswer>,
) -> Box<dyn FnMut() -> gpui_kit::QuitAnswer> {
    Box::new(move || {
        let answer = request();
        if matches!(answer, gpui_kit::QuitAnswer::Refuse) {
            super::startup_failure::note_quit_refused();
        }
        answer
    })
}

impl Platform for ZoomPlatform {
    fn platform_info(&self) -> PlatformInfo {
        self.inner.platform_info()
    }
    fn background_executor(&self) -> BackgroundExecutor {
        self.inner.background_executor()
    }
    fn foreground_executor(&self) -> ForegroundExecutor {
        self.inner.foreground_executor()
    }
    fn text_system(&self) -> Arc<dyn PlatformTextSystem> {
        self.inner.text_system()
    }
    fn run(&self, on_finish_launching: Box<dyn 'static + FnOnce()>) {
        self.inner.run(on_finish_launching);
        super::startup_failure::report_gpu_gone();
    }
    fn quit(&self) {
        super::startup_failure::note_quit_asked();
        self.inner.quit()
    }
    fn set_initial_windowing(&self, request: WindowingRequest) {
        self.inner.set_initial_windowing(request)
    }
    fn request_windowing(&self, request: WindowingRequest) -> Task<AnyResult<()>> {
        self.inner.request_windowing(request)
    }
    fn restart(&self, binary_path: Option<PathBuf>, arguments: Vec<OsString>) {
        super::startup_failure::note_quit_asked();
        self.inner.restart(binary_path, arguments)
    }
    fn set_activation_policy(&self, policy: ActivationPolicy) {
        self.inner.set_activation_policy(policy)
    }
    fn activate(&self, ignoring_other_apps: bool) {
        self.inner.activate(ignoring_other_apps)
    }
    fn hide(&self) {
        self.inner.hide()
    }
    fn hide_other_apps(&self) {
        self.inner.hide_other_apps()
    }
    fn unhide_other_apps(&self) {
        self.inner.unhide_other_apps()
    }
    fn displays(&self) -> Vec<Rc<dyn PlatformDisplay>> {
        self.inner.displays()
    }
    fn primary_display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        self.inner.primary_display()
    }
    fn on_displays_changed(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_displays_changed(callback)
    }
    fn active_window(&self) -> Option<AnyWindowHandle> {
        self.inner.active_window()
    }
    fn window_stack(&self) -> Option<Vec<AnyWindowHandle>> {
        self.inner.window_stack()
    }
    fn is_screen_capture_supported(&self) -> bool {
        self.inner.is_screen_capture_supported()
    }
    fn screen_capture_sources(
        &self,
    ) -> oneshot::Receiver<AnyResult<Vec<Rc<dyn ScreenCaptureSource>>>> {
        self.inner.screen_capture_sources()
    }
    fn open_window(
        &self,
        handle: AnyWindowHandle,
        mut options: WindowParams,
    ) -> AnyResult<Box<dyn PlatformWindow>> {
        let zoom = current_zoom();
        // The minimum size and traffic lights are in GPUI pixels; the
        // window bounds are screen geometry and stay as they are.
        options.window_min_size = options.window_min_size.map(|s| size_out(s, zoom));
        let traffic_light = options
            .titlebar
            .as_ref()
            .and_then(|t| t.traffic_light_position);
        if let Some(titlebar) = options.titlebar.as_mut() {
            titlebar.traffic_light_position = titlebar
                .traffic_light_position
                .map(|p| traffic_light_out(p, zoom));
        }
        let inner = self.inner.open_window(handle, options)?;
        let state = WindowZoom::register(
            zoom,
            inner.content_size(),
            inner.scale_factor(),
            traffic_light,
        );
        Ok(Box::new(ZoomWindow { inner, state }))
    }
    fn window_appearance(&self) -> WindowAppearance {
        self.inner.window_appearance()
    }
    fn set_window_appearance(&self, appearance: Option<WindowAppearance>) {
        self.inner.set_window_appearance(appearance)
    }
    fn button_layout(&self) -> Option<WindowButtonLayout> {
        self.inner.button_layout()
    }
    fn text_scale_factor(&self) -> f32 {
        self.inner.text_scale_factor()
    }
    fn on_text_scale_factor_change(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_text_scale_factor_change(callback)
    }
    // Every `cx.open_url`, `cx.reveal_path` and `cx.open_with_system` in
    // the app passes through here: while the agent UI driver injects
    // input, nothing leaves Quill for the OS (`ui_driver::guard`), whatever
    // element the agent clicked (a message link, a bot button, a link
    // preview, a custom scheme).
    fn open_url(&self, url: &str) {
        if guard::refuse_outside_if_injecting("open a link in the browser") {
            return;
        }
        self.inner.open_url(url)
    }
    fn on_open_urls(&self, callback: Box<dyn FnMut(Vec<String>)>) {
        self.inner.on_open_urls(callback)
    }
    fn register_url_scheme(&self, url: &str) -> Task<AnyResult<()>> {
        self.inner.register_url_scheme(url)
    }
    fn prompt_for_paths(
        &self,
        options: PathPromptOptions,
    ) -> oneshot::Receiver<AnyResult<Option<Vec<PathBuf>>>> {
        self.inner.prompt_for_paths(options)
    }
    fn prompt_for_new_path(
        &self,
        directory: &Path,
        suggested_name: Option<&str>,
    ) -> oneshot::Receiver<AnyResult<Option<PathBuf>>> {
        self.inner.prompt_for_new_path(directory, suggested_name)
    }
    fn can_select_mixed_files_and_dirs(&self) -> bool {
        self.inner.can_select_mixed_files_and_dirs()
    }
    fn reveal_path(&self, path: &Path) {
        if guard::refuse_outside_if_injecting("reveal a file in its folder") {
            return;
        }
        self.inner.reveal_path(path)
    }
    fn open_with_system(&self, path: &Path) {
        if guard::refuse_outside_if_injecting("open a file with its app") {
            return;
        }
        self.inner.open_with_system(path)
    }
    fn on_quit(&self, callback: Box<dyn FnMut() -> bool>) {
        self.inner.on_quit(noting_quit(callback))
    }
    fn on_quit_request(&self, callback: Box<dyn FnMut() -> gpui_kit::QuitAnswer>) {
        self.inner.on_quit_request(noting_refusal(callback))
    }
    fn on_reopen(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_reopen(callback)
    }
    fn on_system_sleep(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_system_sleep(callback)
    }
    fn on_system_wake(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_system_wake(callback)
    }
    fn on_app_lifecycle(&self, callback: Box<dyn FnMut(AppLifecyclePhase)>) {
        self.inner.on_app_lifecycle(callback)
    }
    fn on_memory_warning(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_memory_warning(callback)
    }
    fn gestures(&self) -> Option<Rc<dyn PlatformGestures>> {
        self.inner.gestures()
    }
    fn set_menus(&self, menus: Vec<Menu>, keymap: &Keymap) {
        self.inner.set_menus(menus, keymap)
    }
    fn get_menus(&self) -> Option<Vec<OwnedMenu>> {
        self.inner.get_menus()
    }
    fn set_dock_menu(&self, menu: Vec<MenuItem>, keymap: &Keymap) {
        self.inner.set_dock_menu(menu, keymap)
    }
    fn perform_dock_menu_action(&self, action: usize) {
        self.inner.perform_dock_menu_action(action)
    }
    fn add_recent_document(&self, path: &Path) {
        self.inner.add_recent_document(path)
    }
    fn update_jump_list(
        &self,
        menus: Vec<MenuItem>,
        entries: Vec<smallvec::SmallVec<[PathBuf; 2]>>,
    ) -> Task<Vec<smallvec::SmallVec<[PathBuf; 2]>>> {
        self.inner.update_jump_list(menus, entries)
    }
    fn on_app_menu_action(&self, callback: Box<dyn FnMut(&dyn Action)>) {
        self.inner.on_app_menu_action(callback)
    }
    fn on_will_open_app_menu(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_will_open_app_menu(callback)
    }
    fn on_validate_app_menu_command(&self, callback: Box<dyn FnMut(&dyn Action) -> bool>) {
        self.inner.on_validate_app_menu_command(callback)
    }
    fn debug_state(&self) -> serde_json::Value {
        self.inner.debug_state()
    }
    fn thermal_state(&self) -> ThermalState {
        self.inner.thermal_state()
    }
    fn on_thermal_state_change(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_thermal_state_change(callback)
    }
    fn prevent_idle_sleep(&self, reason: &str) -> Task<AnyResult<ActivityGuard>> {
        self.inner.prevent_idle_sleep(reason)
    }
    fn power_mode(&self) -> gpui_kit::PowerMode {
        self.inner.power_mode()
    }
    fn on_power_mode_change(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_power_mode_change(callback)
    }
    fn set_app_identity(&self, identifier: &str, name: &str) {
        self.inner.set_app_identity(identifier, name)
    }
    fn show_system_notification(&self, notification: SystemNotification) {
        self.inner.show_system_notification(notification)
    }
    fn dismiss_system_notification(&self, tag: &str) -> gpui_kit::Task<()> {
        self.inner.dismiss_system_notification(tag)
    }
    fn on_system_notification_response(
        &self,
        callback: Box<dyn FnMut(SystemNotificationResponse)>,
    ) {
        self.inner.on_system_notification_response(callback)
    }
    fn compositor_name(&self) -> &'static str {
        self.inner.compositor_name()
    }
    fn graphical_environment(&self) -> Option<GraphicalEnvironment> {
        self.inner.graphical_environment()
    }
    fn app_path(&self) -> AnyResult<PathBuf> {
        self.inner.app_path()
    }
    fn path_for_auxiliary_executable(&self, name: &str) -> AnyResult<PathBuf> {
        self.inner.path_for_auxiliary_executable(name)
    }
    fn set_cursor_style(&self, style: CursorStyle) {
        self.inner.set_cursor_style(style)
    }
    fn hide_cursor_until_mouse_moves(&self) {
        self.inner.hide_cursor_until_mouse_moves()
    }
    fn is_cursor_visible(&self) -> bool {
        self.inner.is_cursor_visible()
    }
    fn should_auto_hide_scrollbars(&self) -> bool {
        self.inner.should_auto_hide_scrollbars()
    }
    // While the UI driver injects input the clipboard reads as empty: one
    // choke point for every paste (chord, menu, mini app) of the user's data.
    fn read_from_clipboard(&self) -> Option<ClipboardItem> {
        if guard::refuse_clipboard_if_injecting() {
            return None;
        }
        self.inner.read_from_clipboard()
    }
    fn write_to_clipboard(&self, item: ClipboardItem) {
        self.inner.write_to_clipboard(item)
    }
    fn read_from_clipboard_async(&self) -> Task<Result<Option<ClipboardItem>, ClipboardReadError>> {
        if guard::refuse_clipboard_if_injecting() {
            return Task::ready(Ok(None));
        }
        self.inner.read_from_clipboard_async()
    }
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    fn read_from_primary(&self) -> Option<ClipboardItem> {
        if guard::refuse_clipboard_if_injecting() {
            return None;
        }
        self.inner.read_from_primary()
    }
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    fn write_to_primary(&self, item: ClipboardItem) {
        self.inner.write_to_primary(item)
    }
    #[cfg(target_os = "macos")]
    fn read_from_find_pasteboard(&self) -> Option<ClipboardItem> {
        (!guard::refuse_clipboard_if_injecting()).then(|| self.inner.read_from_find_pasteboard())?
    }
    #[cfg(target_os = "macos")]
    fn write_to_find_pasteboard(&self, item: ClipboardItem) {
        self.inner.write_to_find_pasteboard(item)
    }
    fn write_credentials(&self, url: &str, username: &str, password: &[u8]) -> Task<AnyResult<()>> {
        self.inner.write_credentials(url, username, password)
    }
    #[cfg(target_os = "macos")]
    fn write_credentials_if_not_exists(
        &self,
        url: &str,
        username: &str,
        password: &[u8],
    ) -> Task<AnyResult<bool>> {
        self.inner
            .write_credentials_if_not_exists(url, username, password)
    }
    fn read_credentials(&self, url: &str) -> Task<AnyResult<Option<(String, Vec<u8>)>>> {
        self.inner.read_credentials(url)
    }
    fn delete_credentials(&self, url: &str) -> Task<AnyResult<()>> {
        self.inner.delete_credentials(url)
    }
    fn keyboard_layout(&self) -> Box<dyn PlatformKeyboardLayout> {
        self.inner.keyboard_layout()
    }
    fn keyboard_mapper(&self) -> Rc<dyn PlatformKeyboardMapper> {
        self.inner.keyboard_mapper()
    }
    fn on_keyboard_layout_change(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_keyboard_layout_change(callback)
    }
}

impl PlatformWindow for ZoomWindow {
    fn bounds(&self) -> Bounds<Pixels> {
        self.inner.bounds()
    }
    fn is_maximized(&self) -> bool {
        self.inner.is_maximized()
    }
    fn window_bounds(&self) -> WindowBounds {
        self.inner.window_bounds()
    }
    fn content_size(&self) -> Size<Pixels> {
        size_in(self.inner.content_size(), self.zoom())
    }
    fn visual_viewport_bounds(&self) -> Bounds<Pixels> {
        bounds_in(self.inner.visual_viewport_bounds(), self.zoom())
    }
    fn on_visual_viewport_changed(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_visual_viewport_changed(callback)
    }
    fn prepare_frame(&self) -> bool {
        self.inner.prepare_frame()
    }
    fn resize(&mut self, size: Size<Pixels>) {
        self.inner.resize(size_out(size, self.zoom()))
    }
    fn scale_factor(&self) -> f32 {
        self.inner.scale_factor() * self.zoom()
    }
    fn appearance(&self) -> WindowAppearance {
        self.inner.appearance()
    }
    fn display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        self.inner.display()
    }
    fn mouse_position(&self) -> Point<Pixels> {
        point_in(self.inner.mouse_position(), self.zoom())
    }
    fn modifiers(&self) -> Modifiers {
        self.inner.modifiers()
    }
    fn capslock(&self) -> Capslock {
        self.inner.capslock()
    }
    fn set_input_handler(&mut self, input_handler: PlatformInputHandler) {
        self.inner.set_input_handler(input_handler)
    }
    fn take_input_handler(&mut self) -> Option<PlatformInputHandler> {
        self.inner.take_input_handler()
    }
    fn set_text_input_configuration(&mut self, configuration: TextInputConfiguration) {
        self.inner.set_text_input_configuration(configuration)
    }
    fn prompt(
        &self,
        level: PromptLevel,
        msg: &str,
        detail: Option<&str>,
        answers: &[PromptButton],
    ) -> Option<oneshot::Receiver<usize>> {
        self.inner.prompt(level, msg, detail, answers)
    }
    fn activate(&self) {
        self.inner.activate()
    }
    fn request_attention(&self) {
        self.inner.request_attention()
    }
    fn is_active(&self) -> bool {
        self.inner.is_active()
    }
    fn visibility(&self) -> WindowVisibility {
        self.inner.visibility()
    }
    fn is_hovered(&self) -> bool {
        self.inner.is_hovered()
    }
    fn background_appearance(&self) -> WindowBackgroundAppearance {
        self.inner.background_appearance()
    }
    fn set_title(&mut self, title: &str) {
        self.inner.set_title(title)
    }
    fn set_background_appearance(&self, background_appearance: WindowBackgroundAppearance) {
        self.inner.set_background_appearance(background_appearance)
    }
    fn minimize(&self) {
        self.inner.minimize()
    }
    fn zoom(&self) {
        self.inner.zoom()
    }
    fn toggle_fullscreen(&self) {
        self.inner.toggle_fullscreen()
    }
    fn is_fullscreen(&self) -> bool {
        self.inner.is_fullscreen()
    }
    fn debug_state(&self) -> serde_json::Value {
        self.inner.debug_state()
    }
    fn frame_waker(&self) -> Option<Rc<dyn Fn()>> {
        self.inner.frame_waker()
    }
    unsafe fn attach_native_view(
        &self,
        id: gpui_kit::NativeViewId,
        view: std::ptr::NonNull<std::ffi::c_void>,
    ) -> Option<Box<dyn std::any::Any>> {
        // SAFETY: the caller's contract is passed on unchanged.
        unsafe { self.inner.attach_native_view(id, view) }
    }
    fn set_focused_native_view(&self, id: Option<gpui_kit::NativeViewId>) {
        self.inner.set_focused_native_view(id)
    }
    fn on_hit_test_native_view(
        &self,
        mut callback: Box<dyn FnMut(Point<Pixels>) -> Option<gpui_kit::NativeViewId>>,
    ) {
        let state = Rc::downgrade(&self.state);
        self.inner
            .on_hit_test_native_view(Box::new(move |position| {
                let zoom = state.upgrade().map_or(1., |s| s.zoom.get());
                callback(point_in(position, zoom))
            }))
    }
    fn on_native_view_focused(&self, callback: Box<dyn FnMut(gpui_kit::NativeViewId)>) {
        self.inner.on_native_view_focused(callback)
    }
    fn on_key_down_before_native_view(
        &self,
        callback: Box<dyn FnMut(gpui_kit::KeyDownEvent) -> bool>,
    ) {
        self.inner.on_key_down_before_native_view(callback)
    }
    fn on_request_frame(&self, callback: Box<dyn FnMut(RequestFrameOptions)>) {
        self.inner.on_request_frame(callback)
    }
    fn on_input(&self, mut callback: Box<dyn FnMut(PlatformInput) -> DispatchEventResult>) {
        let state = Rc::downgrade(&self.state);
        self.inner.on_input(Box::new(move |input| {
            let zoom = state.upgrade().map_or(1., |s| s.zoom.get());
            callback(zoom_input(input, zoom))
        }))
    }
    fn on_active_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        self.inner.on_active_status_change(callback)
    }
    fn on_visibility_change(&self, callback: Box<dyn FnMut(WindowVisibility)>) {
        self.inner.on_visibility_change(callback)
    }
    fn on_hover_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        self.inner.on_hover_status_change(callback)
    }
    fn on_resize(&self, callback: Box<dyn FnMut(Size<Pixels>, f32)>) {
        if let Ok(mut slot) = self.state.resize.try_borrow_mut() {
            *slot = Some(callback);
        }
        let state = Rc::downgrade(&self.state);
        self.inner.on_resize(Box::new(move |size, scale| {
            if let Some(state) = state.upgrade() {
                state.raw_size.set(size);
                state.raw_scale.set(scale);
                state.fire_resize();
            }
        }))
    }
    fn on_moved(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_moved(callback)
    }
    fn on_display_changed(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_display_changed(callback)
    }
    fn on_should_close(&self, callback: Box<dyn FnMut() -> bool>) {
        self.inner.on_should_close(callback)
    }
    fn window_control_hit_point(&self) -> Option<Point<Pixels>> {
        self.inner
            .window_control_hit_point()
            .map(|point| point_in(point, self.zoom()))
    }
    fn on_hit_test_window_control(&self, callback: Box<dyn FnMut() -> Option<WindowControlArea>>) {
        self.inner.on_hit_test_window_control(callback)
    }
    fn on_close(&self, callback: Box<dyn FnOnce()>) {
        self.inner.on_close(callback)
    }
    fn on_appearance_changed(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_appearance_changed(callback)
    }
    fn on_button_layout_changed(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_button_layout_changed(callback)
    }
    fn draw(&self, scene: &Scene) {
        self.sync_native_geometry();
        self.inner.draw(scene)
    }
    fn schedule_frame(&self) {
        self.inner.schedule_frame()
    }
    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.inner.sprite_atlas()
    }
    fn snapshot_max_side(&self) -> Option<u32> {
        self.inner.snapshot_max_side()
    }
    fn draw_snapshot(&self, snapshot: &gpui_kit::SnapshotScene) -> bool {
        self.inner.draw_snapshot(snapshot)
    }
    fn take_snapshot_losses(&self) -> gpui_kit::SnapshotLosses {
        self.inner.take_snapshot_losses()
    }
    fn is_subpixel_rendering_supported(&self) -> bool {
        self.inner.is_subpixel_rendering_supported()
    }
    fn get_title(&self) -> String {
        self.inner.get_title()
    }
    fn tabbed_windows(&self) -> Option<Vec<SystemWindowTab>> {
        self.inner.tabbed_windows()
    }
    fn tab_bar_visible(&self) -> bool {
        self.inner.tab_bar_visible()
    }
    fn set_edited(&mut self, edited: bool) {
        self.inner.set_edited(edited)
    }
    fn set_shutdown_block_reason(&self, reason: Option<&str>) {
        self.inner.set_shutdown_block_reason(reason)
    }
    fn set_document_path(&self, path: Option<&Path>) {
        self.inner.set_document_path(path)
    }
    fn can_preview_files(&self) -> bool {
        self.inner.can_preview_files()
    }
    fn preview_file(&self, path: &Path, dismiss_keystrokes: Vec<KeybindingKeystroke>) {
        self.inner.preview_file(path, dismiss_keystrokes)
    }
    fn toggle_simple_fullscreen(&self) {
        self.inner.toggle_simple_fullscreen()
    }
    fn is_simple_fullscreen(&self) -> bool {
        self.inner.is_simple_fullscreen()
    }
    #[cfg(target_os = "macos")]
    fn set_traffic_light_position(&self, position: Point<Pixels>) {
        self.state.traffic_light.set(Some(position));
        self.state.traffic_light_zoom.set(self.zoom());
        self.inner
            .set_traffic_light_position(traffic_light_out(position, self.zoom()))
    }
    #[cfg(target_os = "macos")]
    fn set_native_titlebar_visibility(&self, visible: bool) {
        self.inner.set_native_titlebar_visibility(visible)
    }
    fn show_character_palette(&self) {
        self.inner.show_character_palette()
    }
    fn titlebar_double_click(&self, is_resizable: bool, is_minimizable: bool) {
        self.inner
            .titlebar_double_click(is_resizable, is_minimizable)
    }
    fn on_move_tab_to_new_window(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_move_tab_to_new_window(callback)
    }
    fn on_merge_all_windows(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_merge_all_windows(callback)
    }
    fn on_select_previous_tab(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_select_previous_tab(callback)
    }
    fn on_select_next_tab(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_select_next_tab(callback)
    }
    fn on_toggle_tab_bar(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_toggle_tab_bar(callback)
    }
    fn merge_all_windows(&self) {
        self.inner.merge_all_windows()
    }
    fn move_tab_to_new_window(&self) {
        self.inner.move_tab_to_new_window()
    }
    fn toggle_window_tab_overview(&self) {
        self.inner.toggle_window_tab_overview()
    }
    fn set_tabbing_identifier(&self, identifier: Option<String>) {
        self.inner.set_tabbing_identifier(identifier)
    }
    fn native_window_state(&self) -> Option<Vec<u8>> {
        self.inner.native_window_state()
    }
    fn restore_native_window_state(&self, state: &[u8]) {
        self.inner.restore_native_window_state(state)
    }
    #[cfg(target_os = "windows")]
    fn get_raw_handle(&self) -> windows::Win32::Foundation::HWND {
        self.inner.get_raw_handle()
    }
    fn inner_window_bounds(&self) -> WindowBounds {
        self.inner.inner_window_bounds()
    }
    fn request_decorations(&self, decorations: WindowDecorations) {
        self.inner.request_decorations(decorations)
    }
    fn set_client_corner_radii(&self, radii: gpui_kit::Corners<Pixels>) {
        let zoom = self.zoom();
        self.inner.set_client_corner_radii(gpui_kit::Corners {
            top_left: radii.top_left * zoom,
            top_right: radii.top_right * zoom,
            bottom_right: radii.bottom_right * zoom,
            bottom_left: radii.bottom_left * zoom,
        })
    }
    fn show_window_menu(&self, position: Point<Pixels>) {
        self.inner
            .show_window_menu(point_out(position, self.zoom()))
    }
    fn start_window_move(&self) {
        self.inner.start_window_move()
    }
    fn can_start_external_drag(&self) -> bool {
        self.inner.can_start_external_drag()
    }
    fn start_external_drag(&self, payload: &ExternalDragPayload) -> bool {
        self.inner.start_external_drag(payload)
    }
    fn start_window_resize(&self, edge: ResizeEdge) {
        self.inner.start_window_resize(edge)
    }
    fn set_exclusive_zone(&self, zone: Pixels) {
        self.inner.set_exclusive_zone(out(zone, self.zoom()))
    }
    fn set_input_region(&self, region: Option<&[Bounds<Pixels>]>) {
        let zoom = self.zoom();
        let scaled: Option<Vec<Bounds<Pixels>>> =
            region.map(|r| r.iter().map(|b| bounds_out(*b, zoom)).collect());
        self.inner.set_input_region(scaled.as_deref())
    }
    fn window_decorations(&self) -> Decorations {
        self.inner.window_decorations()
    }
    fn set_app_id(&mut self, app_id: &str) {
        self.inner.set_app_id(app_id)
    }
    fn map_window(&mut self) -> AnyResult<()> {
        self.inner.map_window()
    }
    fn window_controls(&self) -> WindowControls {
        self.inner.window_controls()
    }
    fn set_client_inset(&self, inset: Pixels) {
        self.inner.set_client_inset(out(inset, self.zoom()))
    }
    fn gpu_specs(&self) -> Option<GpuSpecs> {
        self.inner.gpu_specs()
    }
    fn update_ime_position(&self, bounds: Bounds<Pixels>) {
        self.inner
            .update_ime_position(bounds_out(bounds, self.zoom()))
    }
    fn insets(&self) -> WindowInsets {
        let zoom = self.zoom();
        let insets = self.inner.insets();
        WindowInsets {
            safe_area: insets.safe_area.map(|v| inn(*v, zoom)),
            ime: insets.ime.map(|v| inn(*v, zoom)),
            corner_radii: insets.corner_radii.map(|v| inn(*v, zoom)),
        }
    }
    fn on_insets_changed(&self, mut callback: Box<dyn FnMut(WindowInsets)>) {
        let state = Rc::downgrade(&self.state);
        self.inner.on_insets_changed(Box::new(move |insets| {
            let zoom = state.upgrade().map_or(1., |s| s.zoom.get());
            callback(WindowInsets {
                safe_area: insets.safe_area.map(|v| inn(*v, zoom)),
                ime: insets.ime.map(|v| inn(*v, zoom)),
                corner_radii: insets.corner_radii.map(|v| inn(*v, zoom)),
            })
        }))
    }
    fn set_back_handler(&self, callback: Box<dyn FnMut()>) {
        self.inner.set_back_handler(callback)
    }
    fn set_back_enabled(&self, enabled: bool) {
        self.inner.set_back_enabled(enabled)
    }
    fn show_soft_keyboard(&self) {
        self.inner.show_soft_keyboard()
    }
    fn hide_soft_keyboard(&self) {
        self.inner.hide_soft_keyboard()
    }
    fn text_input_state_changed(&self, change: TextInputStateChange) {
        self.inner.text_input_state_changed(change)
    }
    fn play_system_bell(&self) {
        self.inner.play_system_bell()
    }
    fn a11y_init(&self, callbacks: A11yCallbacks) {
        self.inner.a11y_init(callbacks)
    }
    fn a11y_tree_update(&self, tree_update: gpui_kit::accesskit::TreeUpdate) {
        self.inner.a11y_tree_update(tree_update)
    }
    fn a11y_update_window_bounds(&self) {
        self.inner.a11y_update_window_bounds()
    }
    #[cfg(feature = "demo-capture")]
    fn render_to_image(&self, scene: &Scene) -> AnyResult<image::RgbaImage> {
        self.inner.render_to_image(scene)
    }
    fn capture_image(&self, scene: &Scene) -> AnyResult<image::RgbaImage> {
        self.inner.capture_image(scene)
    }
}

#[cfg(test)]
mod tests;
