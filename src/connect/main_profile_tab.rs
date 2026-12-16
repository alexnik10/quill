//! Connect driver: choose the tab your profile or a managed channel opens on.
use super::*;
use crate::ids::{ChatId, RequestId};
use crate::profile_tab::ProfileTab;
use crate::state::{GroupsPurpose, RequestPurpose};
use crate::telegram::envelope::ChatKind;
use crate::telegram::requests::{set_main_profile_tab, set_supergroup_main_profile_tab};

impl<S: JsonSender> ConnectDriver<S> {
    /// `setMainProfileTab` (schema 1.8.68, line 15238). The new value
    /// arrives via `updateUserFullInfo`.
    pub fn set_main_profile_tab(&mut self, tab: ProfileTab) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::SetMainProfileTab, None);
        self.send_json_request(extra, &set_main_profile_tab(extra, tab))
    }

    /// `setSupergroupMainProfileTab` (schema 1.8.68, line 17340). Requires a
    /// channel where the viewer has `can_change_info`.
    pub fn set_supergroup_main_profile_tab(
        &mut self,
        chat_id: ChatId,
        tab: ProfileTab,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() || !self.session.chat_can_change_info(chat_id) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let Some(&ChatKind::Supergroup {
            supergroup_id,
            is_channel: true,
        }) = self.session.chats.get(&chat_id.0).map(|chat| &chat.kind)
        else {
            return Err(ConnectSendError::InvalidRequest);
        };
        let extra = self.session.request(
            RequestPurpose::Groups(GroupsPurpose::SetSupergroupMainProfileTab {
                supergroup_id,
                tab,
            }),
            Some(chat_id),
        );
        self.send_json_request(
            extra,
            &set_supergroup_main_profile_tab(extra, supergroup_id, tab),
        )
    }
}
