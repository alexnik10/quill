//! Connect driver: promoted chats (`chatPosition.source`). The announcement
//! badge text comes from the language pack; "Hide this announcement" is
//! `deleteChatHistory` with `remove_from_chat_list`, which TDLib turns into
//! `help.hidePromoData` for an announcement.
use super::*;
use crate::ids::{ChatId, RequestId};
use crate::promotion::top_promotion;
use crate::state::{LanguagePurpose, RequestPurpose, SettingsPurpose};
use crate::telegram::requests::{delete_chat_history, get_language_pack_keys};

impl<S: JsonSender> ConnectDriver<S> {
    /// The language pack the interface uses, or is switching to.
    fn badge_language(&self) -> String {
        let language = &self.session.settings.language;
        let info = language
            .switching()
            .map(|switch| &switch.info)
            .or(language.current.as_ref());
        match info {
            Some(info) if !info.id.is_empty() => info.id.clone(),
            _ => "en".to_string(),
        }
    }

    /// Ask for the badge text of the announcement types on the list in the
    /// current language, once per type and language. Called from the app's
    /// poll loop; a no-op otherwise.
    pub fn pump_psa_labels(&mut self) {
        self.sync_psa_about();
        if !self.chats_path_active() {
            return;
        }
        let pack = self.badge_language();
        let session = &self.session;
        let kinds: Vec<String> = session
            .chat_list
            .promoted_chats
            .keys()
            .filter_map(|id| session.chats.get(id))
            .filter_map(|chat| top_promotion(session, chat))
            .filter_map(|promotion| promotion.psa_kind().map(str::to_string))
            .collect();
        let plan = self
            .session
            .chat_list
            .psa_labels
            .plan(&pack, kinds.iter().map(String::as_str));
        if plan.keys.is_empty() {
            return;
        }
        let purpose =
            RequestPurpose::Settings(SettingsPurpose::Language(LanguagePurpose::PsaLabels));
        let extra = self.session.request(purpose, None);
        self.session.chat_list.psa_labels.begin(&plan, extra);
        // A send that did not leave counts as a failed ask: the next pump
        // asks again while attempts last.
        if self
            .send_json_request(extra, &get_language_pack_keys(extra, &pack, &plan.keys))
            .is_err()
        {
            self.session.chat_list.psa_labels.fail_request(extra);
        }
    }

    /// Read the saved "box was shown" flags (in the background, once),
    /// show the box of a chat that waited for them, and save new flags.
    pub(crate) fn sync_psa_about(&mut self) {
        self.session.poll_psa_about(crate::clock::Instant::now());
        self.session.chat_list.psa_about.sync_save();
    }

    /// "Hide this announcement": only where tdesktop offers it, a promoted
    /// announcement with a type in a channel the account is not in
    /// (`addHidePromotion`).
    pub fn hide_promotion(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = RequestPurpose::HidePromotion;
        let session = &self.session;
        let hideable = session
            .chats
            .get(&chat_id.0)
            .and_then(|chat| top_promotion(session, chat))
            .is_some_and(|promotion| promotion.can_hide());
        if !hideable || session.requests.has_purpose_for_chat(purpose, chat_id) {
            return Ok(None);
        }
        let extra = self.session.request(purpose, Some(chat_id));
        self.send_json_request(extra, &delete_chat_history(extra, chat_id.0, true, false))
            .map(Some)
    }
}
