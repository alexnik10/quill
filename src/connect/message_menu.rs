//! Connect driver: the message context menu's Report flow, its seen /
//! reacted lists, and the admin moderation actions.
use super::*;
use crate::ids::{ChatId, MessageId, RequestId};
use crate::moderation::ModerationStep;
use crate::state::RequestPurpose;
use crate::state::{Audience, MessagesPurpose, PackTitle, StickersPurpose};
use crate::telegram::envelope::{ChatKind, ChatPermissions, MessageActions, MessageSender};
use crate::telegram::requests::{
    MessageSenderRef, add_profile_audio, delete_chat_messages_by_sender,
    delete_message_reactions_from_sender, delete_messages, delete_poll_option,
    get_installed_sticker_sets, get_message_added_reactions, get_message_author,
    get_message_link_to_item, get_message_read_date, get_message_viewers,
    get_poll_option_properties, get_sticker_set, report_chat_messages, report_supergroup_spam,
};

/// One page of reactors the menu list asks for (Telegram Desktop loads 50
/// at a time).
pub const ADDED_REACTIONS_PAGE: i32 = 50;

/// What the delete box's admin checkboxes ask for on top of the delete
/// itself (`boxes/moderate_messages_box.cpp`).
pub use crate::moderation::ModerateChoice as ModerationChoice;

impl<S: JsonSender> ConnectDriver<S> {
    /// `setMessageFactCheck` for the fact-check dialog (empty removes it).
    pub fn set_fact_check(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        text: &str,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() || message_id.0 <= 0 {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::SetMessageFactCheck, Some(chat_id));
        let json =
            crate::telegram::requests::set_message_fact_check(extra, chat_id, message_id, text);
        match self.sender.send_json(&json) {
            Ok(()) => Ok(extra),
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// The menu's "Save for Notifications": `addSavedNotificationSound`
    /// with the song or voice message's file. The saved-sound list
    /// refetches once TDLib confirms.
    pub fn save_notification_tone(
        &mut self,
        file_id: crate::ids::FileId,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() || file_id.0 <= 0 {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::AddSavedNotificationSound, None);
        let json = crate::telegram::requests::add_saved_notification_sound(extra, file_id);
        match self.sender.send_json(&json) {
            Ok(()) => Ok(extra),
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// Send one step of the Report flow. The first call (empty
    /// `option_id`) opens the flow; later calls echo the option the user
    /// picked, or the details text. `chosen` is `(option text, current
    /// title, current options)` so the dialog can go back one level.
    pub fn report_messages(
        &mut self,
        chat_id: ChatId,
        message_ids: &[MessageId],
        option_id: &str,
        text: &str,
        chosen: Option<(String, String, Vec<crate::telegram::envelope::ReportOption>)>,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if !self.session.chats.contains_key(&chat_id.0) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::ReportMessages, Some(chat_id));
        if option_id.is_empty() && text.is_empty() {
            self.session
                .begin_message_report(chat_id, message_ids.to_vec(), extra);
        } else {
            self.session.message_report_sending(extra, chosen);
        }
        let json = report_chat_messages(extra, chat_id, option_id, message_ids, text);
        match self.sender.send_json(&json) {
            Ok(()) => Ok(extra),
            Err(err) => {
                self.session.requests.take(extra);
                self.session.fail_message_report(extra, err.stage_line());
                Err(err)
            }
        }
    }

    /// Ask who saw / reacted to the message the menu is open on, as far as
    /// `getMessageProperties` allows it. Each list is its own request and
    /// fills in independently.
    pub fn fetch_message_audience(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        actions: MessageActions,
    ) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.session.begin_message_audience(chat_id, message_id);
        let private = matches!(
            self.session.chats.get(&chat_id.0).map(|c| &c.kind),
            Some(ChatKind::Private { .. } | ChatKind::Secret { .. })
        );
        let can_react_list = self
            .session
            .loaded_message(chat_id, message_id)
            .and_then(|m| m.interaction_info.as_ref())
            .and_then(|info| info.reactions.as_ref())
            .is_some_and(|r| r.can_get_added_reactions && !r.reactions.is_empty());
        // Each list is its own request: one that cannot be sent is a failed
        // list, and the others are still asked. The call fails with the first
        // refusal.
        let mut refused = None;
        if actions.can_get_viewers && !private {
            let extra = self.session.request(
                RequestPurpose::Messages(MessagesPurpose::GetMessageViewers {
                    chat_id,
                    message_id,
                }),
                Some(chat_id),
            );
            match self.send_audience(extra, &get_message_viewers(extra, chat_id, message_id)) {
                Ok(()) => self
                    .session
                    .audience_viewers_loading(chat_id, message_id, extra),
                Err(err) => {
                    if let Some(a) = self.session.audience_for(chat_id, message_id) {
                        a.viewers = Audience::Failed;
                    }
                    refused.get_or_insert(err);
                }
            }
        }
        if actions.can_get_read_date && private {
            let extra = self.session.request(
                RequestPurpose::Messages(MessagesPurpose::GetMessageReadDate {
                    chat_id,
                    message_id,
                }),
                Some(chat_id),
            );
            match self.send_audience(extra, &get_message_read_date(extra, chat_id, message_id)) {
                Ok(()) => self
                    .session
                    .audience_read_date_loading(chat_id, message_id, extra),
                Err(err) => {
                    if let Some(a) = self.session.audience_for(chat_id, message_id) {
                        a.read_date = Audience::Failed;
                    }
                    refused.get_or_insert(err);
                }
            }
        }
        if actions.can_get_author {
            let extra = self.session.request(
                RequestPurpose::Messages(MessagesPurpose::GetMessageAuthor {
                    chat_id,
                    message_id,
                }),
                Some(chat_id),
            );
            match self.send_audience(extra, &get_message_author(extra, chat_id, message_id)) {
                Ok(()) => self
                    .session
                    .audience_author_loading(chat_id, message_id, extra),
                Err(err) => {
                    if let Some(a) = self.session.audience_for(chat_id, message_id) {
                        a.author = Audience::Failed;
                    }
                    refused.get_or_insert(err);
                }
            }
        }
        if can_react_list {
            let extra = self.session.request(
                RequestPurpose::Messages(MessagesPurpose::GetMessageAddedReactions {
                    chat_id,
                    message_id,
                    filter: 0,
                    append: false,
                }),
                Some(chat_id),
            );
            let json = get_message_added_reactions(
                extra,
                chat_id,
                message_id,
                None,
                "",
                ADDED_REACTIONS_PAGE,
            );
            match self.send_audience(extra, &json) {
                Ok(()) => self
                    .session
                    .audience_reactions_loading(chat_id, message_id, extra),
                Err(err) => {
                    if let Some(a) = self.session.audience_for(chat_id, message_id) {
                        a.reactions = Audience::Failed;
                    }
                    refused.get_or_insert(err);
                }
            }
        }
        refused.map_or(Ok(()), Err)
    }

    /// A "who reacted" tab: its first page when it was never asked, or
    /// (`more`) the next page of what it lists. `reaction` `None` is the
    /// "All" tab.
    pub fn fetch_reactors_tab(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        reaction: Option<&crate::telegram::envelope::ReactionType>,
        more: bool,
    ) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let filter = reaction.map_or(0, crate::state::reaction_filter_key);
        let Some(audience) = self
            .session
            .messages
            .message_audience
            .as_ref()
            .filter(|a| a.chat_id == chat_id && a.message_id == message_id)
        else {
            return Err(ConnectSendError::InvalidRequest);
        };
        let slot = if filter == 0 {
            Some(&audience.reactions)
        } else {
            audience.filtered.get(&filter)
        };
        let offset = if more {
            match slot.and_then(|slot| slot.ready()) {
                Some(page)
                    if !page.next_offset.is_empty()
                        && !slot.is_some_and(|slot| slot.is_paging()) =>
                {
                    page.next_offset.clone()
                }
                _ => return Ok(()),
            }
        } else if slot.is_some_and(|slot| {
            !matches!(
                slot,
                crate::state::Audience::NotAsked | crate::state::Audience::Failed
            )
        }) {
            return Ok(());
        } else {
            String::new()
        };
        let extra = self.session.request(
            RequestPurpose::Messages(MessagesPurpose::GetMessageAddedReactions {
                chat_id,
                message_id,
                filter,
                append: more,
            }),
            Some(chat_id),
        );
        self.send_audience(
            extra,
            &get_message_added_reactions(
                extra,
                chat_id,
                message_id,
                reaction,
                &offset,
                ADDED_REACTIONS_PAGE,
            ),
        )?;
        if more {
            self.session
                .audience_tab_loading_more(chat_id, message_id, filter, extra);
        } else {
            self.session
                .audience_tab_loading(chat_id, message_id, filter, extra);
        }
        Ok(())
    }

    /// The menu opened on one poll option: ask what it may offer
    /// (`getPollOptionProperties`, answered locally by TDLib).
    pub fn fetch_poll_option_properties(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        option_id: &str,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() || option_id.is_empty() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self.session.request(
            RequestPurpose::Messages(MessagesPurpose::GetPollOptionProperties {
                chat_id,
                message_id,
                option_key: crate::state::poll_option_key(option_id),
            }),
            Some(chat_id),
        );
        self.session
            .begin_poll_option_menu(chat_id, message_id, option_id, extra);
        if let Err(err) = self.send_audience(
            extra,
            &get_poll_option_properties(extra, chat_id, message_id, option_id),
        ) {
            // The menu ends in the error its page draws, not in "Loading".
            if let Some(menu) = self.session.messages.poll_option_menu.as_mut() {
                menu.properties.failed(Some(extra), err.stage_line(), true);
            }
            return Err(err);
        }
        Ok(extra)
    }

    /// "Copy Option Link": `getMessageLink` for the option the menu is over,
    /// only when `pollOptionProperties.can_get_link` said so. The answer takes
    /// the plain message link's road to the clipboard.
    pub fn get_item_link(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        item: &crate::composer::ReplyItem,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let allowed = self
            .session
            .messages
            .poll_option_menu
            .as_ref()
            .is_some_and(|menu| {
                menu.chat_id == chat_id
                    && menu.message_id == message_id
                    && menu.option_id == item.option_id()
                    && menu.properties.data().is_some_and(|p| p.can_get_link)
            });
        if !allowed {
            return Ok(None);
        }
        let extra = self
            .session
            .request(RequestPurpose::GetMessageLink, Some(chat_id));
        self.send_audience(
            extra,
            &get_message_link_to_item(extra, chat_id, message_id, item),
        )?;
        Ok(Some(extra))
    }

    /// "Delete Item" on a poll option (`deletePollOption`). Allowed only
    /// when `pollOptionProperties.can_be_deleted` said so for this option.
    pub fn delete_poll_option(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        option_id: &str,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let allowed = self
            .session
            .messages
            .poll_option_menu
            .as_ref()
            .is_some_and(|menu| {
                menu.chat_id == chat_id
                    && menu.message_id == message_id
                    && menu.option_id == option_id
                    && menu.properties.data().is_some_and(|p| p.can_be_deleted)
            });
        if !allowed {
            return Ok(None);
        }
        let extra = self
            .session
            .request(RequestPurpose::DeletePollOption, Some(chat_id));
        self.send_audience(
            extra,
            &delete_poll_option(extra, chat_id, message_id, option_id),
        )?;
        Ok(Some(extra))
    }

    fn send_audience(&mut self, extra: RequestId, json: &str) -> Result<(), ConnectSendError> {
        self.sender.send_json(json).inspect_err(|_| {
            self.session.requests.take(extra);
        })
    }

    /// The admin checkboxes of the delete box: report the message as spam,
    /// delete everything the sender wrote, drop their reaction, ban or
    /// restrict them. Each is its own request, planned by
    /// [`crate::moderation::plan_moderation`] and gated on what the group
    /// allows (the creator or an admin with the right); nothing here
    /// deletes the message itself.
    pub fn moderate_message(
        &mut self,
        chat_id: ChatId,
        message_ids: &[MessageId],
        user_id: i64,
        choice: ModerationChoice,
    ) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let supergroup_id = match self.session.chats.get(&chat_id.0).map(|c| &c.kind) {
            Some(ChatKind::Supergroup { supergroup_id, .. }) => *supergroup_id,
            _ => return Err(ConnectSendError::InvalidRequest),
        };
        // A refusal after a step went out is a note, not a failure of the
        // whole call: the report or the delete is already running.
        let mut went = false;
        for step in crate::moderation::plan_moderation(choice) {
            let sent = match step {
                ModerationStep::ReportSpam => {
                    let extra = self
                        .session
                        .request(RequestPurpose::ReportSupergroupSpam, Some(chat_id));
                    let json = report_supergroup_spam(extra, supergroup_id, message_ids);
                    self.send_audience(extra, &json).map(|()| true)
                }
                ModerationStep::DeleteAllFromSender => {
                    let extra = self
                        .session
                        .request(RequestPurpose::DeleteChatMessagesBySender, Some(chat_id));
                    let json = delete_chat_messages_by_sender(extra, chat_id, user_id);
                    self.send_audience(extra, &json).map(|()| true)
                }
                ModerationStep::DeleteReactionsFromSender => match message_ids.first() {
                    Some(message_id) => self
                        .delete_message_reactions_from(
                            chat_id,
                            *message_id,
                            MessageSender::User { user_id },
                        )
                        .map(|sent| sent.is_some()),
                    None => Ok(false),
                },
                // Reports and deletes name the user's messages, so the ban
                // goes last; both are gated on `can_restrict_members`.
                ModerationStep::Ban => self
                    .ban_chat_member(chat_id, user_id, 0)
                    .map(|sent| sent.is_some()),
                // View-only: the member stays and can read, nothing else.
                ModerationStep::Restrict => self
                    .restrict_chat_member(chat_id, user_id, 0, &ChatPermissions::default())
                    .map(|sent| sent.is_some()),
            };
            match sent {
                Ok(sent) => went |= sent,
                Err(err) if !went => return Err(err),
                Err(err) => {
                    self.session
                        .chats_state
                        .chat_action_error
                        .push(err.stage_line());
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    /// An admin removes one member's reactions from a message
    /// (`deleteMessageReactionsFromSender`). Allowed only when
    /// `messageProperties.can_delete_reactions` said so for this message.
    pub fn delete_message_reactions_from(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        sender: MessageSender,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let allowed = self
            .session
            .messages
            .menu_actions
            .get(chat_id, message_id)
            .is_some_and(|a| a.can_delete_reactions);
        if !allowed {
            return Ok(None);
        }
        let extra = self.session.request(
            RequestPurpose::Messages(MessagesPurpose::DeleteMessageReactionsFromSender {
                message_id: message_id.0,
                sender,
            }),
            Some(chat_id),
        );
        let sender = match sender {
            MessageSender::User { user_id } => MessageSenderRef::User(user_id),
            MessageSender::Chat { chat_id } => MessageSenderRef::Chat(chat_id),
        };
        let json =
            delete_message_reactions_from_sender(extra, chat_id, message_id, &sender.to_value());
        self.send_audience(extra, &json)?;
        Ok(Some(extra))
    }

    /// "Save to... Profile": add a song to the profile's music. Like
    /// tdesktop's `SavedMusic::save`, a song already saved is left alone and
    /// the track shows at the top of the playlist at once.
    pub fn save_audio_to_profile(
        &mut self,
        file_id: crate::ids::FileId,
        duration: i32,
        title: &str,
        performer: &str,
        file_name: &str,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active()
            || file_id.0 <= 0
            || self.session.profile_audio_known(file_id) == Some(true)
        {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self.session.request(
            RequestPurpose::Media(crate::state::MediaPurpose::AddProfileAudio {
                file_id: file_id.0,
            }),
            None,
        );
        let json = add_profile_audio(extra, file_id.0, duration, title, performer);
        self.send_audience(extra, &json)?;
        self.session
            .local_save_profile_audio(crate::telegram::envelope::ProfileAudio {
                file_id,
                title: title.to_string(),
                performer: performer.to_string(),
                file_name: file_name.to_string(),
                duration,
            });
        Ok(extra)
    }

    /// "Cancel Upload": TDLib stops sending a message that is still being
    /// sent when it is deleted (tdesktop `cancelUploadLayer`). Only a
    /// pending media message qualifies, scheduled ones included.
    pub fn cancel_upload(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let content = self
            .session
            .loaded_message(chat_id, message_id)
            .map(|m| &m.content)
            .or_else(|| {
                self.session
                    .scheduled_in(chat_id)
                    .find(|m| m.id == message_id)
                    .map(|m| &m.content)
            });
        if !self.session.upload_cancellable(chat_id, message_id)
            || content.is_none_or(|c| !crate::upload_view::can_cancel_send(c))
        {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::CancelUpload, Some(chat_id));
        let json = delete_messages(extra, chat_id, &[message_id], false);
        self.send_audience(extra, &json)?;
        Ok(extra)
    }

    /// Open the sticker set a message's sticker belongs to
    /// (`getStickerSet`); the answer lands in `Session::sticker_set_view`.
    pub fn view_sticker_set(&mut self, set_id: i64) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() || set_id == 0 {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self.session.request(
            RequestPurpose::Stickers(StickersPurpose::ViewStickerSet { set_id }),
            None,
        );
        match self.sender.send_json(&get_sticker_set(extra, set_id)) {
            Ok(()) => {
                // The box waits for its set only once the ask went out: a
                // refused send leaves the box that was open as it was.
                self.session.stickers.sticker_set_view =
                    Some(crate::state::StickerSetView::loading(set_id, extra));
                Ok(extra)
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// The message menu's emoji pack footer: fetch the pack's title once
    /// (`getStickerSet`); the answer lands in `Session::emoji_pack_titles`.
    pub fn fetch_emoji_pack_title(&mut self, set_id: i64) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() || set_id == 0 {
            return Ok(());
        }
        // The title is known, or its own ask is still out: the entry holds
        // the request, and the error path takes it out when it fails.
        if self
            .session
            .stickers
            .emoji_pack_titles
            .contains_key(&set_id)
        {
            return Ok(());
        }
        let extra = self.session.request(
            RequestPurpose::Stickers(StickersPurpose::EmojiPackTitle { set_id }),
            None,
        );
        match self.sender.send_json(&get_sticker_set(extra, set_id)) {
            Ok(()) => {
                self.session
                    .stickers
                    .emoji_pack_titles
                    .insert(set_id, PackTitle::Asking(extra));
                Ok(())
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// A custom emoji was tapped: look up its pack's title
    /// (`getStickerSet`); the answer lands in
    /// `Session::custom_emoji_preview`.
    pub fn preview_custom_emoji(
        &mut self,
        emoji_id: i64,
        set_id: i64,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() || set_id == 0 || emoji_id == 0 {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self.session.request(
            RequestPurpose::Stickers(StickersPurpose::CustomEmojiPack { emoji_id, set_id }),
            None,
        );
        match self.sender.send_json(&get_sticker_set(extra, set_id)) {
            Ok(()) => Ok(extra),
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// Download the sticker previews of the open set view. `download_file`
    /// skips a file already local, in flight or stalled, so the upkeep may
    /// call this every frame; a refused send is asked again at the next one.
    pub fn ensure_sticker_set_view_files(&mut self) -> Result<(), ConnectSendError> {
        let Some(view) = self.session.stickers.sticker_set_view.as_ref() else {
            return Ok(());
        };
        let crate::state::StickerSetViewStage::Ready { stickers, .. } = &view.stage else {
            return Ok(());
        };
        let wanted: Vec<crate::ids::FileId> = stickers
            .iter()
            .filter_map(|s| s.display_file_id())
            .take(60)
            .collect();
        self.ensure_media_files(&wanted)
    }

    /// What a sticker message's menu needs to word its sticker items:
    /// whether the set is installed and whether the sticker is a favorite.
    pub fn fetch_sticker_menu_facts(&mut self) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if !self.session.stickers.stickers.installed_loaded() {
            self.sticker_request(
                RequestPurpose::GetInstalledStickerSets,
                get_installed_sticker_sets,
            )?;
        }
        // "Add to Emoji Set" lists the owned emoji sets, which only the
        // media panel loaded so far.
        let installed = &self.session.stickers.emoji.lists.installed;
        if installed.can_ask() || installed.is_outdated() {
            self.emoji_set_request(
                RequestPurpose::GetInstalledEmojiSets,
                crate::telegram::requests_emoji::get_installed_emoji_sets,
            )?;
        }
        self.fetch_editor_stickers()
    }
}
