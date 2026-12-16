//! Channel main profile tab selector inside the Edit Channel dialog
//! (`setSupergroupMainProfileTab`).
#![deny(clippy::indexing_slicing)]

use super::EditSub;
use super::manage::value_row;
use crate::ui::app::QuillApp;
use crate::ui::pressable::action_row;
use crate::ui::status_note::StatusNote;
use gpui_kit::assets::IconName as I;
use gpui_kit::component::button::*;
use gpui_kit::component::*;
use gpui_kit::*;
use quill::ids::ChatId;
use quill::lang::{keys, tr, tr_with};
use quill::profile_tab::ProfileTab;
use quill::telegram::envelope::ChatKind;

impl QuillApp {
    /// Row inside Edit Channel when the viewer has `can_change_info`.
    pub(super) fn supergroup_main_tab_row(
        &self,
        chat_id: ChatId,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let session = self.session()?;
        let chat = session.chats.get(&chat_id.0)?;
        if !chat.is_channel() || !session.chat_can_change_info(chat_id) {
            return None;
        }
        let current = session
            .supergroup_main_profile_tab(chat_id)
            .map_or(tr(keys::Q_PEOPLE_DEFAULT), |tab| tab.label());
        Some(
            div()
                .w_full()
                .debug_selector(|| "group-edit-main-tab".into())
                .child(value_row(
                    "group-edit-main-tab",
                    I::PanelTop,
                    tr(keys::Q_PEOPLE_MAIN_TAB),
                    Some(current.to_string()),
                    cx.listener(|this, _, _, cx| this.open_supergroup_main_tab(cx)),
                    cx,
                ))
                .into_any_element(),
        )
    }

    pub(in crate::ui) fn open_supergroup_main_tab(&mut self, cx: &mut Context<Self>) {
        if let Some(edit) = self.group_edit_box_mut() {
            edit.sub = EditSub::MainProfileTab;
        }
        cx.notify();
    }

    fn close_supergroup_main_tab(&mut self, cx: &mut Context<Self>) {
        if let Some(edit) = self.group_edit_box_mut()
            && matches!(edit.sub, EditSub::MainProfileTab)
        {
            edit.sub = EditSub::None;
        }
        cx.notify();
    }

    fn choose_supergroup_main_tab(
        &mut self,
        chat_id: ChatId,
        tab: ProfileTab,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            match live.driver.set_supergroup_main_profile_tab(chat_id, tab) {
                Ok(_) => {
                    self.set_note(StatusNote::silent(tr_with(
                        keys::Q_PEOPLE_MAIN_TAB_2,
                        &[("label", tab.label())],
                    )));
                    self.close_supergroup_main_tab(cx);
                }
                Err(_) => {
                    self.set_note(StatusNote::error(tr(
                        keys::Q_PEOPLE_COULDNT_SEND_THE_CHANGE_TRY,
                    )));
                    cx.notify();
                }
            }
            return;
        }
        if let Some(session) = self.demo_session.as_mut() {
            if let Some(&ChatKind::Supergroup { supergroup_id, .. }) =
                session.chats.get(&chat_id.0).map(|c| &c.kind)
            {
                session
                    .groups
                    .supergroup_full_infos
                    .entry(supergroup_id)
                    .or_default()
                    .profile
                    .main_profile_tab = Some(tab);
            }
            self.set_note(StatusNote::silent(tr_with(
                keys::Q_PEOPLE_MAIN_TAB_2,
                &[("label", tab.label())],
            )));
            self.close_supergroup_main_tab(cx);
        }
    }

    /// Sub-panel shown inside Edit Channel while `EditSub::MainProfileTab`
    /// is open.
    pub(super) fn supergroup_main_tab_panel(
        &self,
        chat_id: ChatId,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let edit = self.group_edit_box()?;
        if !matches!(edit.sub, EditSub::MainProfileTab) {
            return None;
        }
        let muted = cx.theme().muted_foreground;
        let current = self
            .session()
            .and_then(|s| s.supergroup_main_profile_tab(chat_id));
        let mut panel = div()
            .id("group-edit-main-tab-panel")
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div().flex().items_center().justify_between().pb_1().child(
                    Button::new("group-edit-main-tab-back")
                        .icon(I::ArrowLeft)
                        .label(tr(keys::CREATE_GROUP_BACK))
                        .with_size(self.control_size())
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_supergroup_main_tab(cx);
                        })),
                ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .pb_1()
                    .child(tr(keys::Q_PEOPLE_CHOOSE_WHICH_TAB_CHANNEL)),
            );
        for (index, tab) in ProfileTab::ALL.into_iter().enumerate() {
            panel = panel.child(
                action_row(
                    ("channel-main-tab-choice", index as u64),
                    (current == Some(tab)).then_some(I::CircleCheck),
                    tab.label(),
                    false,
                    cx,
                )
                .debug_selector(move || format!("channel-main-tab-choice-{index}"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.choose_supergroup_main_tab(chat_id, tab, cx);
                })),
            );
        }
        Some(panel.into_any_element())
    }
}
