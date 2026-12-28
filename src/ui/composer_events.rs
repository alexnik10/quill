//! The compose field and what typing in it does: markdown, instant and
//! system text replacements, the typing indicator, the draft, the `/`,
//! `@`, `#` and `:emoji` menus, inline mode, spell check, sticker
//! suggestions, and Enter.
//! One wiring for the main window's composer and every chat window's.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::*;
use quill::composer::{SendKeyMode, should_send_on_enter};
use quill::lang::{keys, tr};

/// Consecutive composer edits within this window share one undo step.
pub(super) const COMPOSER_UNDO_GROUP_INTERVAL: std::time::Duration =
    std::time::Duration::from_secs(1);

impl QuillApp {
    /// A compose field with Quill's placeholder, growth, send key and
    /// formatting, with [`Self::subscribe_composer_events`] attached.
    pub(super) fn new_composer_field(
        send_key_mode: SendKeyMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TextareaState> {
        // Send-key mode drives kit's newline-vs-submit behavior: plain
        // Enter submits only in Enter mode; in CtrlEnter mode it inserts
        // a newline and Ctrl/Cmd+Enter sends.
        let submit_on_enter = send_key_mode == SendKeyMode::Enter;
        let composer = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx)
                .placeholder(tr(keys::MESSAGE_PH))
                .auto_grow(1, 8)
                .submit_on_enter(submit_on_enter)
                .undo_group_interval(COMPOSER_UNDO_GROUP_INTERVAL);
            // Formatting shows in the field (codex:composer-input).
            state.set_span_styler(Some(super::composer_field::span_styler()), cx);
            state
        });
        Self::subscribe_composer_events(&composer, window, cx);
        composer
    }

    /// React to edits, focus and Enter in `composer`. The handlers read
    /// `self.composer` and the composer state, so they run with the
    /// field's window in place: an edit made inside another window's scope
    /// is delivered after that scope ends (`chat_window::slot`).
    pub(super) fn subscribe_composer_events(
        composer: &Entity<TextareaState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.subscribe_in(
            composer,
            window,
            |this, state, event: &InputEvent, window, cx| {
                this.in_window_of(window, cx, |this, window, cx| {
                    this.on_composer_event(state, event, window, cx)
                });
            },
        )
        .detach();
    }

    /// An edit, focus change or Enter in a compose field, with the field's
    /// window in place (`in_window_of`).
    fn on_composer_event(
        &mut self,
        state: &Entity<TextareaState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut text = state.read(cx).value();
        if matches!(event, InputEvent::Change) {
            self.follow_edit_marks(cx);
            let prev = self.composer_ui.echo.set(text.clone());
            if let Some(replaced) = self.apply_instant_replace(&prev, &text, window, cx) {
                text = replaced;
            } else if self.apply_markdown_replacement(&prev, window, cx) {
                // `**bold**` typed: the markers became formatting.
                text = state.read(cx).value();
                self.composer_ui.echo.set(text.clone());
            } else {
                // A macOS text replacement shortcut ended by this keystroke.
                self.queue_system_text_replace(&prev, &text, window, cx);
            }
            self.end_button_command_menu(cx);
            self.sync_composer_typing(&text);
            self.retry_failed_link_preview(&prev, &text);
            self.close_stale_rich_paste_notice(&text, window, cx);
            self.note_open_draft(true, cx);
        }
        // Phase 3.3: the `/` menu tracks the composer text (Blur
        // dismisses it); Enter picks the highlighted command
        // instead of sending while the menu is open.
        match event {
            InputEvent::Blur => {
                self.close_command_menu(cx);
                self.close_inline_results(cx);
                self.close_mention_menu(cx);
                self.close_suggest_menu(false, cx);
            }
            _ => {
                self.sync_command_menu(cx);
                self.sync_mention_menu(cx);
                self.sync_suggest_menu(true, cx);
                self.sync_inline_mode(cx);
                // codex:spellcheck-native: shift underlines with
                // the edit and debounce a background re-check.
                self.sync_spellcheck(&text, cx);
                self.sync_composer_suggestions(&text, cx);
            }
        }
        if let InputEvent::PressEnter { secondary, shift } = event {
            let marked = state.update(cx, |input, cx| input.marked_text_range(window, cx));
            if should_send_on_enter(
                quill::composer::enter_event_from_kit(*shift, *secondary, marked),
                self.chat_prefs.send_key_mode,
            ) {
                if self.pick_inline_result_selection(window, cx) {
                    // Enter was consumed by the inline results.
                } else if self.pick_mention_selection(window, cx) {
                    // Enter completed the highlighted mention.
                } else if self.pick_suggest_selection(false, window, cx) {
                    // Enter inserted the highlighted hashtag/emoji.
                } else if self.pick_command_menu_selection(window, cx) {
                    // Enter was consumed by the open menu.
                } else if !text.trim().is_empty()
                    || !self.pending_attachments().is_empty()
                    || self.forward_bar_here()
                    || self.chat_ui.is_editing()
                {
                    let markup = self.composer_markup(cx);
                    self.submit_composer(
                        quill::composer::send_text_on_enter(markup, self.chat_prefs.send_key_mode),
                        crate::ui::composer_sends::SendOnce::default(),
                        window,
                        cx,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod tests {
    use super::COMPOSER_UNDO_GROUP_INTERVAL;
    use gpui_kit::component::Root;
    use gpui_kit::component::input::Textarea;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{
        AppContext as _, Entity, IntoElement, ParentElement as _, Render, Styled as _,
        TestAppContext, VisualTestContext, div, px, size,
    };
    use std::time::Duration;

    struct FieldHost(Entity<gpui_kit::component::input::TextareaState>);

    impl Render for FieldHost {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            div().size_full().child(Textarea::new(&self.0))
        }
    }

    #[gpui_kit::test]
    fn composer_field_coalesces_immediate_typing_into_one_undo_step(cx: &mut TestAppContext) {
        assert!(!COMPOSER_UNDO_GROUP_INTERVAL.is_zero());
        cx.update(gpui_kit::init);
        let composer_cell = std::rc::Rc::new(std::cell::Cell::new(None));
        let composer_in = composer_cell.clone();
        let window = cx.open_window(size(px(600.), px(400.)), |window, cx| {
            let app = cx.new(|cx| crate::ui::app::QuillApp::new_with_demo(window, cx, None, None));
            let field = app.update(cx, |_, cx| {
                super::QuillApp::new_composer_field(quill::composer::SendKeyMode::Enter, window, cx)
            });
            composer_in.set(Some(field.clone()));
            let view = cx.new(|_| FieldHost(field));
            Root::new(view, window, cx)
        });
        let composer = composer_cell.take();
        assert!(composer.is_some(), "composer field should be initialized");
        if let Some(composer) = composer {
            let mut vcx = VisualTestContext::from_window(window.into(), cx);
            vcx.update(|window, cx| {
                window.activate_window();
                window.render_frame(cx);
                composer.update(cx, |state, cx| state.focus(window, cx));
                window.render_frame(cx);
                window.input("a", cx);
                window.input("b", cx);
                assert_eq!(composer.read(cx).value(), "ab");

                window.press("secondary-z", cx);
                window.render_frame(cx);
                assert_eq!(composer.read(cx).value(), "");
            });
        }

        let split_cell = std::rc::Rc::new(std::cell::Cell::new(None));
        let split_in = split_cell.clone();
        let split_window = cx.open_window(size(px(600.), px(400.)), |window, cx| {
            let field = cx.new(|cx| {
                gpui_kit::component::input::TextareaState::new(window, cx)
                    .undo_group_interval(Duration::ZERO)
            });
            split_in.set(Some(field.clone()));
            let view = cx.new(|_| FieldHost(field));
            Root::new(view, window, cx)
        });
        let split = split_cell.take();
        assert!(split.is_some(), "split field should be initialized");
        if let Some(split) = split {
            let mut split_vcx = VisualTestContext::from_window(split_window.into(), cx);
            split_vcx.update(|window, cx| {
                window.activate_window();
                window.render_frame(cx);
                split.update(cx, |state, cx| state.focus(window, cx));
                window.render_frame(cx);
                window.input("a", cx);
                window.input("b", cx);
                assert_eq!(split.read(cx).value(), "ab");

                window.press("secondary-z", cx);
                window.render_frame(cx);
                assert_eq!(split.read(cx).value(), "a");
            });
        }
    }
}
