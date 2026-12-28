//! The panel as a reaction selector: opening it for a message or for the
//! quick reaction, and what a picked cell does then.
#![deny(clippy::indexing_slicing)]

use super::*;

impl QuillApp {
    /// Telegram Desktop's expanded reaction selector: the emoji panel in
    /// reaction mode, where the message menu was.
    pub(in crate::ui) fn open_reaction_selector(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Not `close_message_menu`: the selector shows this message's
        // reaction options, which that would drop.
        self.message_ui.menu.close_menu();
        self.pickers.reaction_search_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
        self.retry_reaction_art();
        self.enter_selector_mode(PanelMode::Reaction(ReactionTarget {
            chat_id,
            message_id,
            position,
        }));
        if let Some(live) = self.live.as_mut() {
            // Loads the installed custom emoji packs.
            let _ = live.driver.open_media_panel();
        }
        cx.notify();
    }

    /// Settings, "Quick reaction": the full selector, for Premium.
    pub(in crate::ui) fn open_quick_reaction_selector(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pickers.reaction_search_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
        self.retry_reaction_art();
        self.enter_selector_mode(PanelMode::QuickReaction(position));
        if let Some(live) = self.live.as_mut() {
            // Loads the installed custom emoji packs.
            let _ = live.driver.open_media_panel();
        }
        cx.notify();
    }

    /// In reaction mode a cell reacts (and closes) instead of inserting.
    pub(in crate::ui) fn react_from_panel(
        &mut self,
        choice: quill::state::ReactionChoice,
        from: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        // A cell draws an emoji with U+FE0F; the reaction goes by the name
        // TDLib offered it under, or a pick is refused.
        let choice = match (choice, self.session()) {
            (quill::state::ReactionChoice::Emoji(shown), Some(session)) => {
                let target = self.pickers.media_panel.reaction();
                let name = session.reaction_name(target.map(|t| (t.chat_id, t.message_id)), &shown);
                quill::state::ReactionChoice::Emoji(name)
            }
            (choice, _) => choice,
        };
        if self.pickers.media_panel.quick_reaction() {
            self.set_default_reaction(choice, cx);
            self.close_media_panel(cx);
            return true;
        }
        let Some(target) = self.pickers.media_panel.reaction() else {
            return false;
        };
        // React first: the Premium gate reads the message's options, which
        // closing the panel forgets.
        self.pick_reaction(target.chat_id, target.message_id, choice, from, cx);
        self.close_media_panel(cx);
        true
    }
}
