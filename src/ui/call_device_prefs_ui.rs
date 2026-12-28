//! The "Other" rows of Settings > Calls: "Accept calls on this device" for
//! the current session (`toggleSessionCanAcceptCalls`) and "Open system
//! sound preferences". Rules in `quill::call_device_prefs`.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use gpui_base::Disableable;
use gpui_kit::component::button::Button;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::*;
use quill::call_device_prefs::{
    ACCEPT_CALLS_TITLE, SYSTEM_PREFS_TITLE, current_session_accepts_calls, system_sound_target,
};
use quill::lang::{keys, tr};

impl QuillApp {
    pub(super) fn call_device_prefs_section(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let settings = self.session().map(|session| &session.settings);
        let current = settings
            .and_then(|settings| settings.sessions.data().map(Vec::as_slice))
            .and_then(current_session_accepts_calls);
        let mutating = settings.is_some_and(|settings| settings.sessions_op.is_mutating());
        // The sessions list is asked for when the Calls page opens
        // (`fetch_call_settings`), not from this render.
        let target = system_sound_target();
        if current.is_none() && target.is_none() {
            return None;
        }
        let mut block = div().flex().flex_col().gap_1().px_2().py_1();
        if let Some((session_id, on)) = current {
            block = block.child(
                self.setting_spot(
                    &["calls.accept_on_device"],
                    div()
                        .id("call-accept-here")
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Switch::new("call-accept-here-switch")
                                .checked(on)
                                .disabled(mutating)
                                .accessibility_label(ACCEPT_CALLS_TITLE)
                                .on_click(cx.listener(move |this, &requested, _, cx| {
                                    if requested != on {
                                        this.toggle_session_calls(session_id, cx);
                                    }
                                })),
                        )
                        .child(div().min_w_0().text_sm().child(ACCEPT_CALLS_TITLE)),
                    cx,
                ),
            );
        }
        if let Some(target) = target {
            let ids: &'static [&'static str] = if current.is_some() {
                &["calls.system_sound_prefs"]
            } else {
                &["calls.system_sound_prefs", "calls.accept_on_device"]
            };
            block = block.child(
                self.setting_spot(
                    ids,
                    div().flex().child(
                        Button::new("call-system-sound-prefs")
                            .label(SYSTEM_PREFS_TITLE)
                            .small()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let failure = tr(keys::Q_OPS_COULDNT_OPEN_THE_SYSTEM_SOUND);
                                this.open_system_settings(target, failure, cx);
                            })),
                    ),
                    cx,
                ),
            );
        }
        Some(block.text_color(cx.theme().foreground).into_any_element())
    }
}
