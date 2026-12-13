//! The chat window's view: the window itself, its slot, the scope around
//! its body's layout and paint, and its kit dialog layer.

use super::super::app::QuillApp;
use super::super::command_shortcuts::CommandActions;
use super::super::frame_clock::follow_app_unless_held;
use super::super::glyph_sweep;
use super::super::image_budget::{BoundedImageCache, CacheScope, WindowDraw};
use super::super::keyboard_home::KeyboardHome;
use super::super::shell::QuillShell;
use super::super::window_actions::WindowActions;
use super::cover::WindowPlace;
use super::slot::{SharedSlot, WindowSlot, scope_probe};
use gpui_kit::component::{Root, StyledExt, TitleBar};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::ids::ChatId;
use std::cell::RefCell;
use std::rc::Rc;

/// One chat window's view. `QuillApp` builds the body with this window's
/// slot swapped in; see `slot` and [`WindowScope`].
pub(crate) struct ChatWindowView {
    owner: WeakEntity<QuillApp>,
    chat_id: ChatId,
    pub(super) slot: SharedSlot,
    /// The window's image cache, the one its slot holds, kept here so the
    /// render scopes the body to it without reading the shared slot.
    images: Entity<BoundedImageCache>,
    /// Hosts this window's kit dialog (the same registry as the main
    /// window's shell; the dialog opens where the input asked for it).
    pub(super) shell: Entity<QuillShell>,
    /// The native title last handed to the platform.
    title_shown: String,
    /// This window is kept out of screen capture (a secret chat, or its
    /// viewer showing a secret chat's media): each window has its own.
    capture_blocked: bool,
    /// Where this window's keyboard goes when what had it is gone.
    keyboard: KeyboardHome,
    _observe: Subscription,
    /// The window's activation, bounds and display (`cover`).
    _placed: [Subscription; 3],
}

impl ChatWindowView {
    fn new(
        owner: Entity<QuillApp>,
        chat_id: ChatId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let slot = owner.update(cx, |app, cx| WindowSlot::new(app, chat_id, window, cx));
        let shell = cx.new(|_| QuillShell::new(owner.clone()));
        let observe = follow_app_unless_held(&owner, window.window_handle().window_id(), cx);
        let mut keyboard = KeyboardHome::new(cx);
        keyboard.watch(window, cx, |this, cx| {
            let Some(owner) = this.owner.upgrade() else {
                return Vec::new();
            };
            let app = owner.read(cx);
            if app.account.passcode.is_locked() {
                return Vec::new();
            }
            if app.windows.scope == Some(this.chat_id) {
                return vec![
                    app.composer.read(cx).focus_handle(cx),
                    app.message_ui.history_focus.clone(),
                    app.frame.focus_forum.clone(),
                ];
            }
            this.slot
                .try_borrow()
                .ok()
                .map(|slot| {
                    vec![
                        slot.composer_focus(cx),
                        slot.history_focus(),
                        slot.forum_focus(),
                    ]
                })
                .unwrap_or_default()
        });
        let placed = [
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    // The battery probe rests while no window is in front.
                    quill::wake::BATTERY.poke();
                }
                glyph_sweep::window_activation(
                    window.window_handle().window_id(),
                    window.is_window_active(),
                );
                if !window.is_window_active() {
                    // A pointer held on the video editor's strip loses its
                    // mouse-up to another window.
                    let chat_id = this.chat_id;
                    let _ = this.owner.update(cx, |app, cx| {
                        app.in_window_scope(Some(chat_id), cx, |app, cx| {
                            app.release_lost_video_drag(cx)
                        })
                    });
                }
                this.placed(window, cx);
            }),
            cx.observe_window_bounds(window, Self::placed),
            cx.observe_window_display(window, Self::placed),
        ];
        Self {
            owner: owner.downgrade(),
            chat_id,
            images: slot.images.clone(),
            slot: Rc::new(RefCell::new(slot)),
            shell,
            title_shown: String::new(),
            capture_blocked: false,
            keyboard,
            _observe: observe,
            _placed: placed,
        }
    }

    /// The window was activated or deactivated, moved, resized or went to
    /// another display: the app learns it at once, whether or not the
    /// window draws (a minimized one may not).
    fn placed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (chat_id, active) = (self.chat_id, window.is_window_active());
        let place = WindowPlace::of(window, window.display(cx).map(|display| display.id()));
        let bounds = window.bounds();
        let _ = self.owner.update(cx, |app, cx| {
            app.chat_window_placed(chat_id, active, place, bounds, cx);
        });
    }

    #[cfg(test)]
    #[cfg(feature = "demo-capture")]
    pub(crate) fn chat_id(&self) -> ChatId {
        self.chat_id
    }

    /// The window is going away: close its boxes, flush the draft and tell
    /// the app. `window` is this window while it can still run their
    /// closes (`None`: the platform already destroyed it, and its
    /// per-window boxes go with its state).
    pub(super) fn closing(
        &mut self,
        reopenable: bool,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let me = cx.entity_id();
        let chat_id = self.chat_id;
        let _ = self.owner.update(cx, |app, cx| {
            // The app lists the window until its bookkeeping runs (the
            // bookkeeping unlists it): one that is not listed was closed
            // already, by this window's earlier close report or by an
            // account switch that came before the platform's. Running it
            // again would act on a window of the same chat the app has now.
            if !app.windows.lists_view(me) {
                return;
            }
            // Its boxes close against its own state, before it goes.
            if let Some(window) = window {
                app.close_window_boxes(chat_id, window, cx);
            }
            app.in_window_scope(Some(chat_id), cx, |app, cx| app.flush_leaving_draft(cx));
            // Where the window stood, for "Reopen closed window".
            let bounds = app.windows.window_bounds(chat_id).filter(|_| reopenable);
            app.chat_window_closed(chat_id, bounds, cx);
        });
    }

    /// Whether this window is kept out of screen capture.
    #[cfg(test)]
    pub(super) fn is_capture_blocked(&self) -> bool {
        self.capture_blocked
    }

    /// Close the window from inside it (title bar close, Cmd/Ctrl+W).
    pub(crate) fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.closing(true, Some(window), cx);
        window.remove_window();
    }
}

impl Render for ChatWindowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app) = self.owner.upgrade() else {
            window.remove_window();
            return div().into_any_element();
        };
        let chat_id = self.chat_id;
        // The chat or the session went away: the window goes with it
        // (Telegram Desktop `closeChatFromWindows`, and a separate window
        // closes when its peer becomes unavailable). So does a window the
        // session keeps no view for: it could only show another window's.
        let (alive, title) = app.update(cx, |app, cx| {
            let alive = app.pane_mode() == super::super::app::PaneMode::Ready
                && app.session().is_some_and(|session| {
                    session.chats.contains_key(&chat_id.0)
                        && session.window_chats.contains(&chat_id)
                });
            (alive, app.chat_window_title(chat_id, cx))
        });
        if !alive {
            self.closing(false, Some(window), cx);
            let handle = window.window_handle();
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            });
            return div().size_full().into_any_element();
        }
        if app.read(cx).account.passcode.is_locked() {
            // The lock draws no history: this window's widgets go off
            // screen, so they stop running and polling (round 18 C #8), as
            // the main window's do.
            app.update(cx, |app, _| app.widgets_left_window(Some(chat_id)));
            return self.render_locked(&app, window, cx);
        }
        if self.title_shown != title {
            window.set_window_title(&title);
            self.title_shown = title;
        }
        let active = window.is_window_active();
        let bounds = window.bounds();
        let place = WindowPlace::of(window, window.display(cx).map(|display| display.id()));
        let view_id = cx.entity_id();
        // A window may draw in the middle of another window's input: the
        // scope in place then is restored afterwards.
        let (outer, outer_tick) = app.update(cx, |app, cx| {
            let placed = app.windows.note_place(chat_id, active, place, bounds);
            if placed.activation_changed {
                // The gate follows it now, not at the main window's next
                // render, which a minimized main window never draws.
                app.follow_windows(cx);
            }
            app.set_window_chat_active(chat_id, active);
            // The call windows follow the call while this window is the one
            // drawing: the main window may be hidden or minimized.
            app.sync_call_windows(cx);
            if placed.moved {
                app.schedule_chat_windows_save(cx);
            }
            app.chat_frame_starts(chat_id, WindowDraw::Whole, window, cx);
            let outer = app.windows.scope;
            app.set_window_scope(Some(chat_id));
            let outer_tick = app.frame.tick_view.replace(Some(view_id));
            // Spoiler specks this window painted last frame keep drifting.
            if super::super::spoiler_fx::take_text_painted(window)
                || super::super::spoiler_fx::revealing()
            {
                app.request_animation_tick(30, cx);
            }
            let history_drawn = app.slices.window.history_drawn();
            app.inline_videos_frame_start(history_drawn, window, cx);
            (outer, outer_tick)
        });
        // The kit dialog this window hosts, built with its state in place.
        self.shell.update(cx, |shell, cx| {
            shell.sync_kit_dialogs_in(Some(chat_id), window, cx)
        });
        let dialog_open = self.shell.read(cx).dialog_open();
        let (body, autoscroll, capture_blocked, (strip, backdrop), announcer) =
            app.update(cx, |app, cx| {
                app.release_viewer_key_probe(window, cx);
                app.viewer_follow_window_fullscreen(window);
                app.note_window_width(window, cx);
                app.seed_history_width(f32::from(window.viewport_size().width));
                // The window's half of the frame upkeep, with its state in
                // place (a window whose view is gone runs none of it). Its
                // viewer may draw an HDR frame: this window goes to extended
                // range for it, as the main window does.
                if app.windows.scope == Some(chat_id) {
                    app.frame.announcer.enter_unlocked();
                    app.sync_viewer_hdr(window);
                    app.per_window_upkeep(window, cx);
                }
                let body = app.chat_window_body(chat_id, window, cx);
                // A submenu opened by key focuses its first row once drawn.
                app.frame.menu.items.apply_pending_focus(window, cx);
                let capture_blocked = app.capture_block_wanted();
                let strip = (app.look(), app.window_backdrop_layer(cx));
                if app.windows.scope == Some(chat_id) {
                    app.drain_window_a11y_notes();
                }
                let announcer = app.frame.announcer.render();
                (
                    body,
                    app.autoscroll_layer(cx),
                    capture_blocked,
                    strip,
                    announcer,
                )
            });
        if capture_blocked != self.capture_blocked
            && super::super::capture_block::apply_sharing(window, capture_blocked)
        {
            self.capture_blocked = capture_blocked;
        }
        let disk_bar = app.update(cx, |app, cx| {
            app.set_window_scope(outer);
            app.frame.tick_view.set(outer_tick);
            app.disk_low_banner(cx)
        });
        let view = cx.weak_entity();
        super::super::window_frame::sync(window, cx, app.read(cx).appearance.native_window_frame);
        let title_bar = super::super::window_frame::FrameTitleBar::new()
            .strip(strip)
            .on_close_window({
                let view = view.clone();
                move |_, window, cx| {
                    let _ = view.update(cx, |this, cx| this.close(window, cx));
                }
            })
            .caption(
                div()
                    .font_semibold()
                    .text_sm()
                    .truncate()
                    .child(self.title_shown.clone()),
            );
        let root = div()
            .id("chat-window")
            .size_full()
            .relative()
            .flex()
            .flex_col()
            // Floating: the wallpaper under the strip and the cards.
            .children(backdrop)
            .on_action({
                let view = view.clone();
                move |_: &super::super::actions::CloseWindow, window, cx| {
                    let _ = view.update(cx, |this, cx| this.close(window, cx));
                }
            })
            .chat_window_command_actions(self.owner.clone(), chat_id)
            // The composer, history, selection, in-chat search and viewer
            // actions, as on the main root.
            .window_actions(self.owner.clone(), Some(chat_id))
            // The app's own commands (lock, quit, theme, Settings) and the
            // window's chrome, as from the main window.
            .chat_window_app_actions(self.owner.clone(), Some(chat_id))
            // The viewer's Space release (a tap or the end of a hold), as on
            // the main root; key-downs reach it through the interceptor.
            .capture_key_up({
                let app = self.owner.clone();
                move |event: &KeyUpEvent, _, cx| {
                    let handled = app
                        .update(cx, |app, cx| {
                            app.note_window_press(Some(chat_id));
                            app.viewer_key_up(&event.keystroke.key, cx)
                        })
                        .unwrap_or(false);
                    if handled {
                        cx.stop_propagation();
                    }
                }
            })
            // Window-wide text selection, as in the main window.
            .child(gpui_kit::base::TextSelectionLayer)
            .child(scope_probe(self.owner.clone(), Some(chat_id)))
            .child(self.keyboard.anchor())
            // Input here keeps the user online and the auto-lock away, as
            // input in the main window does.
            .child(crate::ui::presence::input_probe())
            .child(title_bar)
            .children(disk_bar)
            .child(WindowScope {
                app: self.owner.clone(),
                target: Some(chat_id),
                child: CacheScope::new(self.images.clone(), body).into_any_element(),
            })
            .child(announcer);
        // Middle-click autoscroll's mark and stop-on-press, as on the main
        // window's root.
        autoscroll
            .on(root, self.owner.clone())
            .when(dialog_open, |this| {
                // Kit dialog contents paint at priority 10; occlude the
                // body right below them (as the main shell does).
                this.child(
                    deferred(
                        anchored().position(point(px(0.), px(0.))).child(
                            div()
                                .id("chat-window-dialog-barrier")
                                .w(window.viewport_size().width)
                                .h(window.viewport_size().height)
                                .occlude(),
                        ),
                    )
                    .with_priority(9),
                )
            })
            .into_any_element()
    }
}

impl ChatWindowView {
    /// The window while Quill is locked: its title bar, named Quill, not
    /// the chat, and the lock screen with this window's own field. Nothing
    /// else is built or bound, and the window's root layer drops the kit's
    /// layers (`passcode::lock_layer`), so no box of this window shows.
    fn render_locked(
        &mut self,
        app: &Entity<QuillApp>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chat_id = self.chat_id;
        let title = "Quill".to_string();
        if self.title_shown != title {
            window.set_window_title(&title);
            self.title_shown = title;
        }
        let (body, (strip, backdrop), announcer) = app.update(cx, |app, cx| {
            // A locked window is not looked at, focused or not: its chat
            // notifies and sounds (`shown_in_active_window`).
            app.set_window_chat_active(chat_id, false);
            let outer = app.windows.scope;
            app.set_window_scope(Some(chat_id));
            app.frame.announcer.enter_locked();
            // The viewer the lock closed gives the window back its full
            // screen Space here too, before its deadline passes unseen.
            app.viewer_follow_window_fullscreen(window);
            let body = app.chat_window_body(chat_id, window, cx);
            let strip = (app.look(), app.window_backdrop_layer(cx));
            let announcer = app.frame.announcer.render();
            app.set_window_scope(outer);
            (body, strip, announcer)
        });
        let view = cx.weak_entity();
        let title_bar = super::super::window_frame::FrameTitleBar::new()
            .strip(strip)
            .on_close_window({
                let view = view.clone();
                move |_, window, cx| {
                    let _ = view.update(cx, |this, cx| this.close(window, cx));
                }
            })
            .caption(
                div()
                    .font_semibold()
                    .text_sm()
                    .child(self.title_shown.clone()),
            );
        div()
            .id("chat-window-locked-root")
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .on_action(move |_: &super::super::actions::CloseWindow, window, cx| {
                let _ = view.update(cx, |this, cx| this.close(window, cx));
            })
            .children(backdrop)
            .child(scope_probe(self.owner.clone(), Some(chat_id)))
            .child(title_bar)
            .child(WindowScope {
                app: self.owner.clone(),
                target: Some(chat_id),
                child: body,
            })
            .child(announcer)
            .into_any_element()
    }
}

/// Marks a window body's layout and paint as `target`'s window's
/// (`None`: the main window's): rows the message scroller builds lazily,
/// and everything else that renders during layout or paint, read that
/// window's state. The scope in place before each phase is restored after
/// it, since a window may draw in the middle of another window's input.
pub(in crate::ui) struct WindowScope {
    app: WeakEntity<QuillApp>,
    target: Option<ChatId>,
    child: AnyElement,
}

impl WindowScope {
    /// Wrap a window's content.
    pub(in crate::ui) fn new(
        app: WeakEntity<QuillApp>,
        target: Option<ChatId>,
        child: AnyElement,
    ) -> Self {
        Self { app, target, child }
    }

    fn scoped<R>(&self, cx: &mut App, f: impl FnOnce(&mut App) -> R) -> R {
        let target = self.target;
        let (outer, outer_tick) = self
            .app
            .update(cx, |app, _| {
                let outer = app.windows.scope;
                app.set_window_scope(target);
                let view = target.and_then(|chat| app.windows.view_id_for(chat));
                (outer, app.frame.tick_view.replace(view))
            })
            .unwrap_or((None, None));
        let result = f(cx);
        let _ = self.app.update(cx, |app, _| {
            app.set_window_scope(outer);
            app.frame.tick_view.set(outer_tick);
        });
        result
    }
}

impl Element for WindowScope {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut child = std::mem::replace(&mut self.child, Empty.into_any_element());
        let layout_id = self.scoped(cx, |cx| child.request_layout(window, cx));
        self.child = child;
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let mut child = std::mem::replace(&mut self.child, Empty.into_any_element());
        self.scoped(cx, |cx| child.prepaint(window, cx));
        self.child = child;
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut child = std::mem::replace(&mut self.child, Empty.into_any_element());
        self.scoped(cx, |cx| child.paint(window, cx));
        self.child = child;
    }
}

/// Open the window for `chat_id` at `bounds`. The kit `Root` hosts the
/// window's own dialog and notification layers; the title bar is Quill's
/// (kit `TitleBar`, like the main window's). Returns the window, its view
/// and its slot; the caller registers them before the window first draws.
pub(super) fn open_chat_window(
    owner: Entity<QuillApp>,
    screen: super::super::on_screen::ScreenEpoch,
    chat_id: ChatId,
    bounds: Bounds<Pixels>,
    cx: &mut App,
) -> Task<Result<AnyWindowHandle, String>> {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(380.), px(400.))),
        titlebar: Some(TitlebarOptions {
            title: Some("Quill".into()),
            appears_transparent: super::super::window_frame::titlebar_hidden(),
            ..TitleBar::title_bar_options()
        }),
        app_owns_titlebar_drag: true,
        window_decorations: super::super::window_frame::window_decorations(),
        app_id: Some(quill::desktop_app_id::get().into()),
        focus: true,
        show: true,
        inactive_frame_interval: Some(super::super::window_frame::INACTIVE_FRAME_INTERVAL),
        ..Default::default()
    };
    let task = cx.open_window(options, move |window, cx| {
        let view = cx.new(|cx| ChatWindowView::new(owner.clone(), chat_id, window, cx));
        let handle = window.window_handle();
        let slot = view.read(cx).slot.clone();
        // Attach the slot before open_window's initial draw/flush_effects runs.
        owner.update(cx, |app, _| {
            if app.screen_epoch() == screen {
                app.windows
                    .attach_opening_window(chat_id, handle, view.downgrade(), slot);
            }
        });
        let weak = view.downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            let _ = weak.update(cx, |this, cx| this.closing(true, Some(window), cx));
            true
        });
        // A platform that destroys the window never asks it to close.
        let gone = view.clone();
        super::super::window_control::when_window_goes(window, cx, move |cx| {
            gone.update(cx, |this, cx| this.closing(false, None, cx));
        });
        window.activate_window();
        cx.new(|cx| Root::new(view, window, cx))
    });
    cx.spawn(async move |_: &mut AsyncApp| {
        let handle = task.await.map_err(|err| err.to_string())?;
        Ok(handle.into())
    })
}
