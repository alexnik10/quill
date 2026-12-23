//! Asks for the stickers of the standard reactions on screen
//! (`quill::reaction_art`). Their files download when a chip draws them.
#![deny(clippy::indexing_slicing)]

use super::{ConnectDriver, ConnectSendError, JsonSender};
use crate::state::RequestPurpose;
use crate::telegram::requests::get_emoji_reaction;

impl<S: JsonSender> ConnectDriver<S> {
    pub(super) fn request_shown_reaction_stickers(&mut self) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Ok(());
        }
        for emoji in self.session.reaction_emoji_to_fetch() {
            let extra = self.session.request(RequestPurpose::GetEmojiReaction, None);
            if let Err(err) = self.sender.send_json(&get_emoji_reaction(extra, &emoji)) {
                self.session.requests.take(extra);
                return Err(err);
            }
            self.session.stickers.reaction_art.asked(&emoji, extra);
        }
        Ok(())
    }
}
