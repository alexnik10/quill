//! Asks for the stickers of the standard reactions on screen
//! (`quill::reaction_art`). Their files download when a chip draws them.
#![deny(clippy::indexing_slicing)]

use super::{ConnectDriver, ConnectSendError, JsonSender};
use crate::state::RequestPurpose;
use crate::telegram::requests::{get_custom_emoji_reaction_animations, get_emoji_reaction};

impl<S: JsonSender> ConnectDriver<S> {
    pub(super) fn request_shown_reaction_stickers(&mut self) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Ok(());
        }
        for emoji in self.session.reaction_emoji_to_fetch() {
            self.request_reaction_stickers(&emoji)?;
        }
        if self.session.reaction_generic_needed() {
            let extra = self
                .session
                .request(RequestPurpose::GetReactionAnimations, None);
            let line = get_custom_emoji_reaction_animations(extra);
            if let Err(err) = self.sender.send_json(&line) {
                self.session.requests.take(extra);
                return Err(err);
            }
            self.session.stickers.reaction_art.asked_generic(extra);
        }
        for file in self.session.reaction_effects_to_fetch() {
            self.download_file(file, 1)?;
        }
        Ok(())
    }

    /// [`Self::request_reaction_stickers`] for a reaction a selector draws
    /// that no shown message or open menu offers.
    pub fn ensure_reaction_stickers(&mut self, emoji: &str) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Ok(());
        }
        self.request_reaction_stickers(emoji)
    }

    /// Asks for `emoji`'s stickers unless they are known or on their way.
    pub(super) fn request_reaction_stickers(
        &mut self,
        emoji: &str,
    ) -> Result<(), ConnectSendError> {
        let requests = &self.session.requests;
        let art = &self.session.stickers.reaction_art;
        if !art.needs(emoji, |request| requests.get(request).is_some()) {
            return Ok(());
        }
        let extra = self.session.request(RequestPurpose::GetEmojiReaction, None);
        if let Err(err) = self.sender.send_json(&get_emoji_reaction(extra, emoji)) {
            self.session.requests.take(extra);
            return Err(err);
        }
        self.session.stickers.reaction_art.asked(emoji, extra);
        Ok(())
    }
}
