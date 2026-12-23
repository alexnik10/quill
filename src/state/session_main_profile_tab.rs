//! The tab a profile opens on (`userFullInfo.main_profile_tab` or
//! `supergroupFullInfo.main_profile_tab`).
use super::*;
use crate::profile_tab::ProfileTab;
use crate::telegram::envelope::ChatKind;

impl Session {
    /// The shared-media tab a profile gallery opens on: the peer's main
    /// profile tab when it maps to a gallery tab, else Media.
    pub fn main_profile_gallery_tab(&self, chat_id: ChatId) -> SharedMediaTab {
        // A topic has no profile of its own to have a main tab: its
        // gallery starts on Media.
        if self.view_media_scope(chat_id) != crate::ids::TopicId::None {
            return SharedMediaTab::default();
        }
        let tab = if let Some(user_id) = self.private_chat_user_id(chat_id) {
            self.user_full_info(user_id)
                .and_then(|info| info.extras.main_profile_tab)
        } else {
            self.supergroup_main_profile_tab(chat_id)
        };
        tab.and_then(|tab| tab.shared_media_tab())
            .unwrap_or_default()
    }

    /// A supergroup or channel's main profile tab, as last reported by
    /// `supergroupFullInfo`.
    pub fn supergroup_main_profile_tab(&self, chat_id: ChatId) -> Option<ProfileTab> {
        let ChatKind::Supergroup { supergroup_id, .. } = self.chats.get(&chat_id.0)?.kind else {
            return None;
        };
        self.supergroup_full_info(supergroup_id)?
            .profile
            .main_profile_tab
    }

    /// Your own main profile tab, as last reported by `userFullInfo`.
    pub fn my_main_profile_tab(&self) -> Option<ProfileTab> {
        let me = self.my_user_id?;
        self.user_full_info(me)?.extras.main_profile_tab
    }
}
