//! The message field as an element: the kit `Textarea` over the composer's
//! state with what is drawn on it (the inline bot's hint, spelling
//! underlines as text decorations, the words that have an emoji). One state, drawn in one
//! place at a time: the composer bar, or the send box while picked files
//! wait in it, where the field is the caption (`send_card`).

use super::*;
use quill::lang::{keys, tr};

impl QuillApp {
    /// The button of the emoji, sticker and GIF panel.
    pub(in crate::ui) fn composer_emoji_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("composer-emoji")
            .icon(IconName::FaceSlightlySmiling)
            .ghost()
            .tooltip(if self.sticker_panel_open() {
                tr(keys::Q_CHAT_CLOSE_STICKERS)
            } else {
                tr(keys::Q_CHAT_STICKERS)
            })
            .accessibility_label(tr(keys::Q_CHAT_STICKERS))
            .on_click(cx.listener(|this, _, _, cx| {
                this.toggle_media_panel(super::media_panel::PanelTab::Emoji, cx);
            }))
    }

    pub(in crate::ui) fn composer_field(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        // Red wavy underlines under the misspelled words.
        self.sync_spellcheck_decorations(cx);
        div()
            .id("composer-field")
            .relative()
            .flex_1()
            .min_w_0()
            // A field shorter than the buttons beside it is centred on them.
            .when_some(self.shape().composer_field_min_height(), |field, height| {
                field.min_h(px(height)).flex().items_center()
            })
            .map(|field| self.emoji_words_hover(field, cx))
            // tdesktop hides the field behind a rich draft's preview.
            .when(self.shown_rich_draft().is_some(), |field| field.hidden())
            // Scopes Cmd/Ctrl+K to "edit link" here (see
            // `composer_bindings`).
            .key_context(super::keybindings::COMPOSER_CONTEXT)
            .child(
                Textarea::new(&self.composer)
                    .with_size(self.control_size())
                    .appearance(false)
                    .bordered(false)
                    .aria_label(tr(keys::SR_CHAT_COLUMN_MESSAGE))
                    // The draft comes back over the field when an emptied
                    // edit's delete lands: take nothing until then.
                    .disabled(self.chat_ui.edit_deleting().is_some())
                    // Custom emoji drawn inline (codex:composer-input).
                    .token(self.composer_token_renderer(cx))
                    // codex:spellcheck-native: suggestions / Add to
                    // Dictionary / Ignore on a misspelled word.
                    .context_menu({
                        let owner = cx.entity().downgrade();
                        move |_, window, cx| {
                            QuillApp::composer_context_menu(owner.clone(), window, cx)
                        }
                    }),
            )
            // The inline bot's hint after `@bot `.
            .when_some(self.inline_bot_hint_overlay(cx), |wrap, hint| {
                wrap.child(hint)
            })
            // Words that have an emoji.
            .when_some(self.emoji_word_highlights(cx), |wrap, wash| {
                wrap.child(wash)
            })
    }
}
