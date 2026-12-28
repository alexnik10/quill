//! A basic group picked as a channel's discussion group: TDLib links only
//! supergroups, so the person is asked, then it is upgraded and linked
//! (tdesktop `EditDiscussionLinkBox` `Controller::choose`).
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use crate::ui::dialogs::{GroupSettingsAction, GroupSettingsView};
use gpui_kit::component::button::*;
use gpui_kit::*;
use quill::ids::ChatId;
use quill::lang::{keys, tr, tr_with};

impl QuillApp {
    /// A row of the discussion picker: a supergroup links, a basic group
    /// asks first.
    pub(super) fn pick_discussion_group(&mut self, group: ChatId, cx: &mut Context<Self>) {
        if self.chat_is_basic_group(group) {
            self.set_group_settings_view(GroupSettingsView::ConfirmLinkUpgrade(group), cx);
        } else {
            self.group_settings_action(GroupSettingsAction::LinkGroup(group), cx);
        }
    }

    /// Title, body and footer of the question.
    pub(super) fn link_upgrade_parts(
        &self,
        channel: ChatId,
        group: ChatId,
        cx: &mut Context<Self>,
    ) -> (String, AnyElement, AnyElement) {
        let title = |chat: ChatId| {
            self.session()
                .and_then(|session| session.chats.get(&chat.0))
                .map_or_else(
                    || tr(keys::Q_PEOPLE_THIS_CHAT).to_string(),
                    |c| c.title.clone(),
                )
        };
        let lines = [
            tr_with(
                keys::MANAGE_DISCUSSION_GROUP_SURE,
                &[("group", &title(group)), ("channel", &title(channel))],
            ),
            tr(keys::MANAGE_DISCUSSION_GROUP_PRIVATE).to_string(),
            tr(keys::MANAGE_DISCUSSION_GROUP_WARNING).replace("**", ""),
            tr_with(
                keys::Q_PEOPLE_UPGRADE_SUPERGROUP_SURE,
                &[("title", &title(group))],
            ),
        ];
        let body = lines
            .into_iter()
            .fold(div().flex().flex_col().gap_2().text_sm(), |body, line| {
                body.child(div().child(line))
            })
            .into_any_element();
        let footer = div()
            .flex()
            .gap_2()
            .child(
                Button::new("b7-link-upgrade-confirm")
                    .label(tr(keys::MANAGE_DISCUSSION_GROUP_LINK))
                    .primary()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.group_settings_action(GroupSettingsAction::UpgradeAndLink(group), cx);
                        this.set_group_settings_view(GroupSettingsView::Discussion, cx);
                    })),
            )
            .child(
                Button::new("b7-back")
                    .label(tr(keys::CREATE_GROUP_BACK))
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_group_settings_view(GroupSettingsView::Discussion, cx);
                    })),
            )
            .into_any_element();
        (tr(keys::MANAGE_DISCUSSION_GROUP).to_string(), body, footer)
    }
}
