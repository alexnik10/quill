//! Wasm32 no-op stub for the C++ message-widget runtime (`native/widget`).

use super::backend::Resources;
use quill::message_widget::surface::{ContentSafeArea, SafeArea};
use std::sync::{Arc, Mutex};

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FontMetrics {
    pub ascent: f32,
    pub descent: f32,
    pub height: f32,
    pub x_height: f32,
    pub zero_width: f32,
    pub em_ascent: f32,
    pub em_descent: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct State {
    pub dirty: bool,
    pub wants_tick: bool,
    pub frame_requested: bool,
    pub next_tick_in: f64,
    pub px_width: u32,
    pub px_height: u32,
}

pub struct Shared {
    pub events: Box<dyn Fn(String) + Send + Sync>,
    pub resources: Arc<Mutex<Resources>>,
}

pub struct Native;

impl Native {
    pub fn create(_html: &str, _options: &str, _shared: Shared) -> Result<Self, String> {
        Err("wasm32".into())
    }

    pub fn set_visible(&mut self, _visible: bool) {}
    pub fn set_theme(&mut self, _theme: &str) {}
    pub fn set_data(&mut self, _data: &str) {}
    pub fn set_width(&mut self, _width: f64) {}
    pub fn set_content_safe_area(&mut self, _area: ContentSafeArea) {}
    pub fn set_safe_area(&mut self, _area: SafeArea) {}
    pub fn set_viewport_height(&mut self, _height: f64) {}
    pub fn respond(&mut self, _token: u64, _outcome: Result<&str, i32>) {}
    pub fn pointer(
        &mut self,
        _action: i32,
        _x: f64,
        _y: f64,
        _primary: bool,
        _modifiers: i32,
        _button: i32,
    ) {
    }
    pub fn hover(&mut self, _action: i32, _x: f64, _y: f64, _modifiers: i32) {}
    pub fn selected_text(&mut self) -> String {
        String::new()
    }
    pub fn clear_selection(&mut self) -> bool {
        false
    }
    pub fn cursor(&mut self) -> String {
        String::new()
    }
    pub fn state(&mut self) -> State {
        State::default()
    }
    pub fn tick(&mut self, _time_ms: f64) {}
    pub fn paint(&mut self) -> Option<String> {
        None
    }
    pub fn trim(&mut self) {}
}
