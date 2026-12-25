//! The Enter presses the message field does not get to act on itself.
#![deny(clippy::indexing_slicing)]

use gpui_kit::{Context, Focusable as _, Keystroke, Window};
use quill::composer::SendKeyMode;

use super::app::QuillApp;

impl QuillApp {
    /// `true` when this Enter was taken before the focused message field
    /// saw it:
    ///
    /// - with "Send with Enter", Ctrl/Cmd+Enter starts a new line (lib_ui
    ///   `InputField::ShouldSubmit` is false for it);
    /// - with "Send with Ctrl+Enter", plain Enter still picks the
    ///   highlighted suggestion (tdesktop `FieldAutocomplete::eventFilter`
    ///   takes Enter whatever sends). Left to the field, it would break the
    ///   line first and the list would be gone.
    pub(super) fn composer_enter_key(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let modifiers = keystroke.modifiers;
        if modifiers.shift
            || modifiers.alt
            || !self.composer.read(cx).focus_handle(cx).is_focused(window)
        {
            return false;
        }
        let composing = self.composer.update(cx, |input, cx| {
            gpui_kit::EntityInputHandler::marked_text_range(input, window, cx).is_some()
        });
        if composing {
            return false;
        }
        // tdesktop takes Ctrl or Cmd, so both on macOS.
        let secondary = modifiers.control || (cfg!(target_os = "macos") && modifiers.platform);
        match self.chat_prefs.send_key_mode {
            SendKeyMode::Enter if secondary => {
                self.composer.update(cx, |input, cx| {
                    input.replace("\n", window, cx);
                });
                true
            }
            SendKeyMode::CtrlEnter if !secondary => {
                self.pick_inline_result_selection(window, cx)
                    || self.pick_mention_selection(window, cx)
                    || self.pick_suggest_selection(false, window, cx)
                    || self.pick_command_menu_selection(window, cx)
            }
            _ => false,
        }
    }
}
