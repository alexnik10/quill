//! The bar of a chat TDLib marked as spam by itself (TDLib 1.8.72
//! `chat.is_marked_as_spam`, tdesktop `ContactStatus` `Type::Spam`): "This
//! message was automatically marked as spam." over "Block user" and "Not
//! spam". It replaces the add/block and report bars; a bot-invite or
//! join-request bar comes first (`Session::shows_auto_spam_bar`).
use super::*;
use quill::state::Session;

impl QuillApp {
    /// A debug build reserves this builder's whole frame on entry, so it
    /// stays out of `chat_action_bar_view` (docs/decisions/main-thread-stack.md).
    #[inline(never)]
    pub(super) fn auto_spam_bar(
        &self,
        session: &Session,
        chat_id: ChatId,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let user_id = private_user_id(&session.chats.get(&chat_id.0)?.kind)?;
        let asked = session.not_spam_asked(chat_id);
        let dismissible = session
            .chat_action_bar(chat_id)
            .is_some_and(ChatActionBar::is_dismissible);
        let block = Self::bar_button("action-bar-block".into(), tr(keys::Q_CHAT_BLOCK_USER), true)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_block_bar_dialog(chat_id, user_id, Some(true), cx);
            }));
        let not_spam = Self::bar_button(
            "action-bar-not-spam".into(),
            tr(keys::NEW_CONTACT_NOT_SPAM),
            false,
        )
        .disabled(asked)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.bar_not_spam(chat_id, cx);
        }));
        Some(
            self.bar_shell("chat-action-bar", cx)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .debug_selector(|| "auto-spam-about".into())
                                .text_xs()
                                .text_color(text_muted())
                                .text_center()
                                .child(tr(keys::NEW_CONTACT_SPAM_ABOUT)),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap_2()
                                .child(
                                    div()
                                        .debug_selector(|| "auto-spam-block".into())
                                        .child(block),
                                )
                                .child(
                                    div()
                                        .debug_selector(|| "auto-spam-not-spam".into())
                                        .child(not_spam),
                                ),
                        ),
                )
                .when(dismissible, |this| {
                    this.child(
                        Button::new("action-bar-close")
                            .icon(gpui_kit::assets::IconName::X)
                            .ghost()
                            .small()
                            .tooltip(tr(keys::Q_CHAT_HIDE))
                            .accessibility_label(tr(keys::Q_CHAT_HIDE))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.bar_dismiss(chat_id, cx);
                            })),
                    )
                })
                .into_any_element(),
        )
    }

    /// "Not spam": `markChatAsNotSpam`; TDLib drops the mark and moves the
    /// chat to the main list, and the answer shows tdesktop's "Noted!".
    fn bar_not_spam(&mut self, chat_id: ChatId, cx: &mut Context<Self>) {
        self.start_bar_work(
            chat_id,
            BarKind::NotSpam,
            |driver| BarWork::start_not_spam(driver, chat_id),
            cx,
        );
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "auto_spam_tests.rs"]
mod tests;
