//! The chat window's body, built by `QuillApp` with the window's slot in
//! place: the forum topic column when the chat is a forum, the
//! conversation (header, history, compose field) and the overlays that
//! belong to it (message menu, reaction selector, link popups, media
//! viewer, photo editor, Instant View). No chat list (Telegram Desktop's
//! single-chat window: `SeparateId::hasChatsList()` is false for
//! `SeparateType::Chat`; a `Forum` window shows the topic list where the
//! chat list was).

use super::super::app::QuillApp;
use crate::ui::dismiss_layer::DismissLayer;
use gpui_kit::TestSupportExt;

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::ids::ChatId;
use quill::state::ForumColumn;

impl QuillApp {
    /// The window's content for `chat_id`. Runs with the window's slot
    /// swapped in (`open_chat` is `chat_id` there), so the shared
    /// conversation, composer and overlay code serves the window.
    pub(super) fn chat_window_body(
        &mut self,
        chat_id: ChatId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // The window's lock field: focus while locked, empty once unlocked.
        self.passcode_frame(window, cx);
        if self.account.passcode.is_locked() {
            // Telegram Desktop's passcode lock covers every window
            // (`Application::lockByPasscode` → `setupPasscodeLock` on each):
            // the same box, unlocking everywhere at once.
            return div()
                .id("chat-window-locked")
                .relative()
                .flex()
                .flex_1()
                .size_full()
                .child(self.lock_overlay(cx))
                .into_any_element();
        }
        // Rows this window painted last frame are what the user saw.
        self.report_visible_history(window.is_window_active(), cx);
        self.report_visible_sponsored(window.is_window_active());
        self.sync_window_userpic_videos(chat_id);
        // Before anything behind the viewer is built.
        self.follow_viewer_cover(cx);
        let effects = self.behind_viewer(cx, |this, cx| {
            this.emoji_effect_overlay(this.effects_window_active(), cx)
        });
        let forum_column = self.forum_column_layout(window);
        let topic_open = self
            .session()
            .is_some_and(|s| s.open_forum_topic().is_some());
        // A narrow forum window shows the topics until one is picked.
        let topics_only = forum_column == ForumColumn::Replacing && !topic_open;
        let column = (forum_column != ForumColumn::Hidden
            && !(forum_column == ForumColumn::Replacing && topic_open))
            .then(|| {
                let pane = crate::ui::shell_layout::ForumPane::Column {
                    chats_button: false,
                    width: self.chat_window_forum_width(window),
                };
                self.behind_viewer(cx, |this, cx| {
                    this.forum_column_view(Some(chat_id), pane, cx)
                })
            });
        let drop_state = self.visible_drop_state(cx);
        let drop_overlay = drop_state.map(|state| self.drop_zone_overlay(state, cx));
        let viewer_open = self.viewer.state.is_open();
        // Without a conversation there is no compose box to sit above.
        let toast_in_body = viewer_open || topics_only;
        let toast = self
            .status_toast_in(Some(chat_id), cx)
            .map(|note| self.chat_window_toast(&note, toast_in_body, window, cx));
        let (composer_toast, body_toast) = if toast_in_body {
            (None, toast)
        } else {
            (toast, None)
        };
        let conversation = (!topics_only).then(|| {
            let history = div()
                .id("chat-window-history")
                .relative()
                .flex()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .on_drag_move(
                    cx.listener(|this, event: &DragMoveEvent<ExternalPaths>, _, cx| {
                        let paths = event.drag(cx).paths().to_vec();
                        this.note_file_drag(&paths, cx);
                    }),
                )
                .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                    this.drop_files_plain(paths.paths(), cx);
                }));
            self.behind_viewer(cx, |this, cx| {
                this.conversation_column(history, cx)
                    .children(composer_toast.map(|toast| {
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            // Over the composer pill when it floats.
                            .bottom(px(this.shape().card_margin))
                            .h(this.slices.composer_height())
                            .child(toast)
                    }))
                    .children(drop_overlay)
                    .children(effects)
                    .test_support()
            })
        });
        let hover_reaction = self.behind_viewer(cx, |this, cx| this.hover_reaction_layer(cx));
        div()
            .id("chat-window-body")
            .relative()
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .children(column)
            .children(conversation)
            // The reaction button on the hovered message, under every layer.
            .children(hover_reaction)
            // MED1: fullscreen media viewer over the window's content.
            .when(viewer_open, |this| {
                this.child(self.media_viewer_panel(
                    crate::ui::media_viewer::ViewerPart::Inline,
                    window,
                    cx,
                ))
            })
            // Above the viewer or the topic list, like the main window's toast.
            .children(body_toast)
            .children(self.custom_emoji_card(cx))
            .children(self.photo_editor_overlay(cx))
            // M1: right-click message context menu.
            .when_some(self.message_ui.menu.at(), |this, menu| {
                this.child(self.message_menu_overlay(menu, window.can_preview_files(), cx))
            })
            // The expanded reaction selector, where the menu was.
            .when_some(self.pickers.media_panel.reaction(), |this, target| {
                let panel = self.media_panel(cx);
                let panel = self.selector_panel(panel);
                this.child(
                    DismissLayer::menu(
                        "reaction-selector-layer",
                        cx.listener(|this, _, _, cx| {
                            this.close_media_panel(cx);
                        }),
                    )
                    .anchored(target.position, panel, self.look(), cx)
                    .decorations(self.panel_painter()),
                )
            })
            // MED4: Instant View reader overlay (above the menu).
            .when_some(self.instant_view_overlay(cx), |this, overlay| {
                this.child(overlay)
            })
            // Link menu and tooltip above the reader, whose links open them.
            .when_some(self.link_popup_overlay(cx), |this, overlay| {
                this.child(overlay)
            })
            .when_some(self.link_tooltip_overlay(cx), |this, overlay| {
                this.child(overlay)
            })
            // A call pressed here that failed to start, or its rating.
            .when_some(self.call_overlay(cx), |this, overlay| this.child(overlay))
            .children(self.reaction_flight_layer(cx))
            .into_any_element()
    }
}
