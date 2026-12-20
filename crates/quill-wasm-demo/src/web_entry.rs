//! Browser entrypoint (`start_quill_demo`), single-threaded `WebPlatform`
//! bootstrap, and `DemoTourState` runner with immediate user handover and
//! `postMessage` bridge to the parent landing page.

use crate::quill_assets::QuillAssets;
use crate::tour::{DemoTourState, IDLE_RESUME_MS, TourStep, TourTick};
use crate::ui::QuillApp;
use crate::ui::wasm_demo_hooks::QuillShell;
use gpui::{AnyWindowHandle, AppContext, Context, Entity, Task, Window, WindowOptions};
use gpui_kit::component::Root;
use gpui_platform_web::WebPlatform;
use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

/// Monotonic browser timestamp in milliseconds (`performance.now()` fallback
/// to `Date.now()`).
fn now_ms() -> u64 {
    let millis = web_sys::window()
        .and_then(|w| w.performance())
        .map(|p| p.now())
        .unwrap_or_else(js_sys::Date::now);
    if millis.is_finite() && millis >= 0.0 {
        millis as u64
    } else {
        0
    }
}

/// Send a JSON-like plain JS object to `window.parent` when embedded in the
/// hero laptop iframe on `site/index.html`.
fn post_to_parent(kind: &str, auto: Option<bool>, caption: Option<&str>) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let Ok(Some(parent)) = window.parent() else {
        return;
    };
    let obj = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&obj, &JsValue::from_str("type"), &JsValue::from_str(kind));
    if let Some(auto) = auto {
        let _ = js_sys::Reflect::set(&obj, &JsValue::from_str("auto"), &JsValue::from_bool(auto));
    }
    if let Some(caption) = caption {
        let _ = js_sys::Reflect::set(
            &obj,
            &JsValue::from_str("caption"),
            &JsValue::from_str(caption),
        );
    }
    let _ = parent.post_message(&obj, "*");
}

/// Applies one scripted tour beat to the live `QuillApp` entity.
fn apply_tour_step(
    step: TourStep,
    app: &Entity<QuillApp>,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    app.update(cx, |app, cx| match step {
        TourStep::WelcomeChat => app.wasm_tour_welcome(window, cx),
        TourStep::ScrollHistory => app.wasm_tour_scroll_history(window, cx),
        TourStep::SwitchChatSecond => app.wasm_tour_switch_chat(window, cx),
        TourStep::TypeReply => app.wasm_tour_type_reply(window, cx),
        TourStep::SubmitReply => app.wasm_tour_submit_reply(window, cx),
        TourStep::OpenPinnedMessages => app.wasm_tour_open_pinned(window, cx),
        TourStep::ClosePinnedMessages => app.wasm_tour_close_pinned(window, cx),
        TourStep::OpenNewsfeed => app.wasm_tour_open_newsfeed(window, cx),
        TourStep::ToggleNewsfeedExpanded => app.wasm_tour_toggle_newsfeed_expanded(window, cx),
        TourStep::ToggleLayoutLook => app.wasm_tour_toggle_layout(window, cx),
        TourStep::ToggleTheme => app.wasm_tour_toggle_theme(window, cx),
    });
}

/// Owns the scheduled tour timer task so dropping the controller cancels it.
struct TourController {
    state: Rc<Cell<DemoTourState>>,
    app: Entity<QuillApp>,
    window_handle: AnyWindowHandle,
    scheduled: Option<Task<()>>,
}

impl TourController {
    fn new(
        state: Rc<Cell<DemoTourState>>,
        app: Entity<QuillApp>,
        window_handle: AnyWindowHandle,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut controller = Self {
            state,
            app,
            window_handle,
            scheduled: None,
        };
        controller.arm_next(cx);
        controller
    }

    fn arm_next(&mut self, cx: &mut Context<Self>) {
        self.scheduled = None;
        let now = now_ms();
        let wait_ms = match self.state.get() {
            DemoTourState::Auto { next_at_ms, .. } => next_at_ms.saturating_sub(now).max(120),
            DemoTourState::UserActive {
                last_input_at_ms, ..
            } => {
                let target = last_input_at_ms.saturating_add(IDLE_RESUME_MS);
                target.saturating_sub(now).max(250)
            }
            DemoTourState::PausedByUser { .. } | DemoTourState::PausedReducedMotion => return,
        };
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(wait_ms))
                .await;
            let _ = this.update(cx, |controller, cx| {
                controller.on_timer(cx);
            });
        });
        self.scheduled = Some(task);
    }

    fn on_timer(&mut self, cx: &mut Context<Self>) {
        let mut state = self.state.get();
        let tick = state.tick(now_ms());
        self.state.set(state);
        if let TourTick::Apply(step) = tick {
            let app = self.app.clone();
            let _ = self.window_handle.update(cx, |_, window, cx| {
                apply_tour_step(step, &app, window, cx);
            });
            post_to_parent("quill-tour-status", Some(true), Some(step.caption()));
        }
        self.arm_next(cx);
    }

    fn on_user_input(&mut self, cx: &mut Context<Self>) {
        let mut state = self.state.get();
        let was_auto = state.is_auto();
        state.on_user_input(now_ms());
        self.state.set(state);
        if was_auto {
            post_to_parent("quill-tour-status", Some(false), Some("Interactive"));
        }
        self.arm_next(cx);
    }

    fn pause_by_user(&mut self, cx: &mut Context<Self>) {
        let mut state = self.state.get();
        state.pause_by_user();
        self.state.set(state);
        self.scheduled = None;
        post_to_parent("quill-tour-status", Some(false), Some("Paused"));
        cx.notify();
    }

    fn resume_by_user(&mut self, cx: &mut Context<Self>) {
        let mut state = self.state.get();
        let tick = state.resume_by_user(now_ms());
        self.state.set(state);
        if let TourTick::Apply(step) = tick {
            let app = self.app.clone();
            let _ = self.window_handle.update(cx, |_, window, cx| {
                apply_tour_step(step, &app, window, cx);
            });
            post_to_parent("quill-tour-status", Some(true), Some(step.caption()));
        }
        self.arm_next(cx);
    }

    fn set_reduced_motion(&mut self, reduced: bool, cx: &mut Context<Self>) {
        let mut state = self.state.get();
        state.set_reduced_motion(reduced, now_ms());
        self.state.set(state);
        let caption = match state {
            DemoTourState::Auto { step, .. } => step.caption(),
            DemoTourState::PausedByUser { .. } => "Paused",
            DemoTourState::UserActive { .. } | DemoTourState::PausedReducedMotion => "Interactive",
        };
        post_to_parent("quill-tour-status", Some(state.is_auto()), Some(caption));
        self.arm_next(cx);
    }
}

/// Attach DOM listeners for immediate user-input handover and parent
/// `postMessage` tour controls.
fn install_browser_listeners(controller: Entity<TourController>, async_cx: gpui::AsyncApp) {
    let Some(window) = web_sys::window() else {
        return;
    };

    for event_name in ["pointerdown", "wheel", "keydown", "touchstart"] {
        let controller = controller.clone();
        let mut cx = async_cx.clone();
        let closure = Closure::<dyn FnMut(web_sys::Event)>::new(move |_event: web_sys::Event| {
            let _ = cx.update_entity(&controller, |ctrl, cx| ctrl.on_user_input(cx));
        });
        let _ =
            window.add_event_listener_with_callback(event_name, closure.as_ref().unchecked_ref());
        closure.forget();
    }

    let controller_msg = controller.clone();
    let mut cx_msg = async_cx;
    let msg_closure =
        Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |event: web_sys::MessageEvent| {
            let data = event.data();
            let Ok(kind) = js_sys::Reflect::get(&data, &JsValue::from_str("type")) else {
                return;
            };
            let Some(kind) = kind.as_string() else {
                return;
            };
            match kind.as_str() {
                "quill-tour-pause" => {
                    let _ =
                        cx_msg.update_entity(&controller_msg, |ctrl, cx| ctrl.pause_by_user(cx));
                }
                "quill-tour-resume" => {
                    let _ =
                        cx_msg.update_entity(&controller_msg, |ctrl, cx| ctrl.resume_by_user(cx));
                }
                "quill-reduced-motion" => {
                    let reduced = js_sys::Reflect::get(&data, &JsValue::from_str("reduced"))
                        .ok()
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let _ = cx_msg.update_entity(&controller_msg, |ctrl, cx| {
                        ctrl.set_reduced_motion(reduced, cx)
                    });
                }
                _ => {}
            }
        });
    let _ =
        window.add_event_listener_with_callback("message", msg_closure.as_ref().unchecked_ref());
    msg_closure.forget();
}

/// Boots Quill's real GPUI UI on the browser canvas (single-threaded
/// `WebPlatform`, WebGPU with automatic WebGL2 fallback) using offline
/// synthetic demo data.
#[wasm_bindgen]
pub fn start_quill_demo(fonts: js_sys::Array, reduced_motion: bool) {
    console_error_panic_hook::set_once();
    gpui_platform_web::init_logging();
    quill::settings::use_isolated_app_root(std::path::PathBuf::from("/wasm-demo"));

    let mut font_buffers: Vec<Cow<'static, [u8]>> = Vec::new();
    for value in fonts.iter() {
        if let Ok(array) = value.dyn_into::<js_sys::Uint8Array>() {
            font_buffers.push(Cow::Owned(array.to_vec()));
        }
    }

    let platform = Rc::new(WebPlatform::new(false));
    gpui::Application::with_platform(platform)
        .with_assets(QuillAssets)
        .run(move |cx| {
            if !font_buffers.is_empty() {
                let _ = cx.text_system().add_fonts(font_buffers);
            }
            gpui_kit::init(cx);
            crate::ui::bind_keys(cx);

            let app_slot: Rc<Cell<Option<Entity<QuillApp>>>> = Rc::new(Cell::new(None));
            let app_slot_in = app_slot.clone();

            let opened = cx.open_window_sync(WindowOptions::default(), move |window, cx| {
                let demo = crate::ui::wasm_demo_hooks::demo_spec();
                let view = cx.new(|cx| {
                    let mut app = QuillApp::new_with_demo(window, cx, None, demo);
                    app.setup_wasm_website_demo(cx);
                    app
                });
                app_slot_in.set(Some(view.clone()));
                let shell = cx.new(|_| QuillShell::new(view));
                cx.new(|cx| Root::new(shell, window, cx))
            });

            match opened {
                Ok(window_handle) => {
                    if let Some(app) = app_slot.take() {
                        let tour_state =
                            Rc::new(Cell::new(DemoTourState::start(now_ms(), reduced_motion)));
                        let controller = cx.new(|cx| {
                            TourController::new(tour_state.clone(), app, window_handle.into(), cx)
                        });
                        install_browser_listeners(controller, cx.to_async());
                        post_to_parent(
                            "quill-demo-ready",
                            Some(tour_state.get().is_auto()),
                            Some(if tour_state.get().is_auto() {
                                TourStep::WelcomeChat.caption()
                            } else {
                                "Interactive"
                            }),
                        );
                    }
                }
                Err(error) => {
                    log::error!("Quill WASM demo failed to open window: {error:#}");
                    post_to_parent("quill-demo-error", None, Some("Graphics unavailable"));
                }
            }
        });
}
