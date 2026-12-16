//! Connect driver: the composer's emoji/sticker panel library and the
//! message reaction picker.
use super::*;
use crate::ids::{ChatId, FileId, MessageId, RequestId};
use crate::state::{MessagesPurpose, StickersPurpose};
use crate::state::{ReactionChoice, RequestPurpose, RequestRollback};
use crate::telegram::requests::{
    clear_recent_reactions as clear_recent_reactions_request, get_installed_sticker_sets,
    get_message_available_reactions, get_recent_stickers, get_sticker_set,
    reaction_type_custom_emoji, reaction_type_emoji, set_message_reaction,
};

/// Download priority for panel cells: below chat thumbnails, above
/// background media.
const PANEL_DOWNLOAD_PRIORITY: i32 = 8;
/// Reactions in the picker's quick strip (`row_size`).
pub const REACTION_STRIP_SIZE: i32 = 8;

impl<S: JsonSender> ConnectDriver<S> {
    /// The panel opened: make sure the installed sticker and custom-emoji
    /// set lists, recent stickers and favorites are (being) loaded. Set
    /// contents load per section via [`Self::ensure_library_sets`].
    pub fn open_media_panel(&mut self) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        // A set whose load failed (a FLOOD_WAIT while scrolling fast) is
        // asked for again when the panel opens next, not left blank until
        // restart.
        self.session.media.media_library.forget_failures();
        if !self.session.stickers.stickers.installed_loaded() {
            self.sticker_request(
                RequestPurpose::GetInstalledStickerSets,
                get_installed_sticker_sets,
            )?;
        }
        let installed = &self.session.stickers.emoji.lists.installed;
        if installed.can_ask() || installed.is_outdated() {
            self.emoji_set_request(
                RequestPurpose::GetInstalledEmojiSets,
                crate::telegram::requests_emoji::get_installed_emoji_sets,
            )?;
        }
        if self.session.stickers.stickers.recent.is_empty() {
            self.sticker_request(RequestPurpose::GetRecentStickers, |id| {
                get_recent_stickers(id, false)
            })?;
        }
        if self.session.stickers.stickers.favorites.is_empty() {
            self.sticker_request_favorites()?;
        }
        Ok(())
    }

    /// Load the contents of the sets whose sections are on screen (capped
    /// in flight; loaded, loading and failed sets are skipped).
    pub fn ensure_library_sets(&mut self, wanted: &[i64]) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        for set_id in self.session.library_sets_to_load(wanted) {
            let extra = self.session.request(
                RequestPurpose::Stickers(StickersPurpose::LoadLibrarySet { set_id }),
                None,
            );
            if let Err(err) = self.sender.send_json(&get_sticker_set(extra, set_id)) {
                self.session.requests.take(extra);
                return Err(err);
            }
            self.session.media.media_library.begin_load(set_id, extra);
        }
        Ok(())
    }

    /// Download the files of the panel cells on screen (static display
    /// files: WEBP stickers, thumbnails of animated ones).
    pub fn ensure_media_files(&mut self, files: &[FileId]) -> Result<(), ConnectSendError> {
        for file_id in files {
            if file_id.0 != 0 {
                self.download_file(*file_id, PANEL_DOWNLOAD_PRIORITY)?;
            }
        }
        Ok(())
    }

    /// Ask which reactions `message_id` may get (the picker's strip and
    /// full list). Each message has its own entry, so a menu open on another
    /// message (in another window) is not disturbed. The app config, with
    /// the per-user reaction limit, is asked for once too.
    pub fn fetch_message_reactions(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if self.session.is_secret_chat(chat_id) {
            return Ok(None);
        }
        let _ = self.ensure_earn_app_config();
        if self
            .session
            .stickers
            .message_reaction_options
            .covers(chat_id, message_id)
        {
            return Ok(None);
        }
        // Already asked: the entry holds the request it waits for, and its
        // error path (a lost request included) takes the entry out.
        if self
            .session
            .stickers
            .message_reaction_options
            .loading_request(chat_id, message_id)
            .is_some()
        {
            return Ok(None);
        }
        let purpose = RequestPurpose::Messages(MessagesPurpose::GetMessageAvailableReactions {
            message_id: message_id.0,
        });
        let extra = self.session.request(purpose, Some(chat_id));
        match self.sender.send_json(&get_message_available_reactions(
            extra,
            chat_id,
            message_id,
            REACTION_STRIP_SIZE,
        )) {
            Ok(()) => {
                self.session
                    .stickers
                    .message_reaction_options
                    .begin(chat_id, message_id, extra);
                Ok(Some(extra))
            }
            Err(err) => {
                self.session.requests.take(extra);
                self.session.stickers.message_reaction_options.set(
                    chat_id,
                    message_id,
                    crate::state::MessageReactionsState::Unavailable,
                );
                Err(err)
            }
        }
    }

    /// Ask what the message context menu may offer for `message_id`
    /// (`getMessageProperties`, answered locally by TDLib). Always asks
    /// again: pin state and the edit window change over time.
    pub fn fetch_message_menu_actions(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.session
            .messages
            .menu_actions
            .forget(chat_id, message_id);
        self.ask_message_menu_actions(chat_id, message_id)
    }

    /// Like [`Self::fetch_message_menu_actions`] but keeps the answer
    /// already held for the message while asking again (a gallery row).
    pub fn refresh_message_menu_actions(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.ask_message_menu_actions(chat_id, message_id)
    }

    fn ask_message_menu_actions(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> Result<RequestId, ConnectSendError> {
        let extra = self.session.request(
            RequestPurpose::Messages(MessagesPurpose::GetMessageMenuActions {
                chat_id,
                message_id,
            }),
            Some(chat_id),
        );
        match self
            .sender
            .send_json(&crate::telegram::requests::get_message_properties(
                extra, chat_id, message_id,
            )) {
            Ok(()) => {
                // Only this ask's answer or error lands on the message.
                self.session
                    .messages
                    .menu_actions
                    .asked(chat_id, message_id, extra);
                Ok(extra)
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// Settings, "Quick reaction": `setDefaultReactionType`. The shown
    /// choice updates at once; TDLib confirms with
    /// `updateDefaultReactionType`.
    pub fn set_default_reaction(
        &mut self,
        choice: &ReactionChoice,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let value = match choice {
            ReactionChoice::Emoji(emoji) => reaction_type_emoji(emoji),
            ReactionChoice::CustomEmoji(id) => reaction_type_custom_emoji(*id),
        };
        let extra = self
            .session
            .request(RequestPurpose::SetDefaultReactionType, None);
        match self
            .sender
            .send_json(&crate::telegram::requests::set_default_reaction_type(
                extra, value,
            )) {
            Ok(()) => {
                let previous = self
                    .session
                    .stickers
                    .default_reaction
                    .replace(choice.clone());
                if let Some(pending) = self.session.requests.pending_mut(extra) {
                    pending.rollback = Some(RequestRollback::DefaultReaction {
                        previous,
                        shown: choice.clone(),
                    });
                }
                Ok(extra)
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// Add `choice` to the message, or remove it when it's already ours.
    pub fn toggle_reaction_choice(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        choice: &ReactionChoice,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let Some(message) = self
            .session
            .histories
            .get(&chat_id.0)
            .and_then(|history| history.messages.get(&message_id.0))
        else {
            return Err(ConnectSendError::InvalidRequest);
        };
        if !self.session.can_react_to(message) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let reactions = message
            .interaction_info
            .as_ref()
            .and_then(|info| info.reactions.as_ref());
        let (chosen, value) = match choice {
            ReactionChoice::Emoji(emoji) => (
                reactions.is_some_and(|r| r.chosen_emoji(emoji)),
                reaction_type_emoji(emoji),
            ),
            ReactionChoice::CustomEmoji(id) => (
                reactions.is_some_and(|r| r.chosen_custom_emoji(*id)),
                reaction_type_custom_emoji(*id),
            ),
        };
        let purpose = if chosen {
            RequestPurpose::RemoveMessageReaction
        } else {
            RequestPurpose::AddMessageReaction
        };
        let extra = self.session.request(purpose, Some(chat_id));
        match self.sender.send_json(&set_message_reaction(
            extra, chat_id, message_id, value, !chosen,
        )) {
            Ok(()) => {
                self.session.set_own_reaction_for(
                    extra,
                    chat_id,
                    message_id,
                    &choice.reaction_type(),
                    !chosen,
                );
                Ok(extra)
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// Clear recently used message reactions (`clearRecentReactions`,
    /// schema 1.8.67, line 14702). Clears cached recent lists immediately
    /// and rolls back on TDLib error.
    pub fn clear_recent_reactions(&mut self) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::ClearRecentReactions, None);
        match self
            .sender
            .send_json(&clear_recent_reactions_request(extra))
        {
            Ok(()) => {
                let saved = self
                    .session
                    .stickers
                    .message_reaction_options
                    .clear_recent();
                if let Some(pending) = self.session.requests.pending_mut(extra) {
                    pending.rollback = Some(RequestRollback::RecentReactions(saved));
                }
                Ok(extra)
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }
}
